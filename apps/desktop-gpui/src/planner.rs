//! Chapter plans are temporary, independent of the open series and export
//! workspace. Each expanded title owns its filter, range and virtual scroll.
use super::*;
use catalog_search::Listing;
use chapter_rules::{SortKey, select_by_text};
use gpui_component::scroll::ScrollbarHandle;
use illustrations::icon;
use scene::*;
use series::{ChapterGrid, order::visible_chapters};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct DownloadPlan {
    generation: u64,
    cancel: Option<CancelFlag>,
    entries: Vec<Entry>,
    cursor: Option<(usize, usize)>,
    outer: Option<(f32, ListState)>,
}

struct Entry {
    id: String,
    title: String,
    open: bool,
    listing: Option<Result<Listing, String>>,
    locked: Vec<bool>,
    saved: HashMap<String, usize>,
    picked: BTreeSet<usize>,
    shown: Vec<usize>,
    available: usize,
    sort: (SortKey, bool),
    fields: Option<Fields>,
    scroll: UniformListScrollHandle,
}

struct Fields {
    filter: Entity<InputState>,
    range: Entity<InputState>,
    error: Option<String>,
}

impl Entry {
    fn loaded(&self) -> Option<&Listing> {
        self.listing.as_ref()?.as_ref().ok()
    }

    fn refresh(&mut self, db: &LibraryDb, queue: &queue::DownloadQueue) {
        let Some(Ok(listing)) = &self.listing else {
            return;
        };
        let book = db.find(&self.id).filter(|b| !b.is_imported());
        self.saved.clear();
        self.saved.extend(
            book.into_iter()
                .flat_map(|b| &b.chapters)
                .enumerate()
                .map(|(i, c)| (c.key.clone(), i)),
        );
        // A set avoids rescanning thousands of queued chapters for every row.
        let mut queued = HashSet::new();
        for b in queue.batches.iter().filter(|b| b.series_id == self.id) {
            let keys = if b.status.is_active() {
                &b.plan
            } else {
                &b.failed
            };
            queued.extend(keys.iter().map(String::as_str));
        }
        self.locked.clear();
        self.locked.extend(listing.requests.iter().map(|r| {
            book.is_none()
                || r.options.is_empty()
                || r.key
                    .as_ref()
                    .is_none_or(|key| self.saved.contains_key(key) || queued.contains(key.as_str()))
        }));
        self.available = self.locked.iter().filter(|&&locked| !locked).count();
        self.picked.retain(|&i| self.locked.get(i) == Some(&false));
    }

    fn project(&mut self, filter: &str) {
        if let Some(data) = self.loaded() {
            self.shown = visible_chapters(&data.merged, filter, self.sort.0, self.sort.1);
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn choose(&mut self, limit: usize) {
        self.picked = self
            .locked
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, &locked)| (!locked).then_some(i))
            .take(limit)
            .collect();
    }

    fn apply_range(&mut self, cx: &App) {
        let Some(data) = self.loaded() else {
            return;
        };
        let numbers = data.requests.iter().map(|r| r.number).collect::<Vec<_>>();
        let Some(fields) = self.fields.as_mut() else {
            return;
        };
        match select_by_text(&fields.range.read(cx).value(), &numbers) {
            Ok(selected) => {
                fields.error = None;
                self.picked = selected.into_iter().filter(|&i| !self.locked[i]).collect();
            }
            Err(e) => fields.error = Some(e),
        }
    }
}

impl DownloadPlan {
    pub fn close(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
        self.entries.clear();
        self.cursor = None;
        self.outer = None;
    }

    pub fn refresh(&mut self, db: &LibraryDb, queue: &queue::DownloadQueue) {
        for entry in &mut self.entries {
            entry.refresh(db, queue);
        }
    }

    pub fn grid<'a>(&'a self, slot: usize, app: &'a Point) -> Option<ChapterGrid<'a>> {
        let entry = self.entries.get(slot)?;
        let data = entry.loaded()?;
        Some(ChapterGrid {
            app,
            slot: Some(slot),
            cursor: self.cursor.filter(|(i, _)| *i == slot).map(|(_, row)| row),
            book: &entry.id,
            shown: &entry.shown,
            picked: &entry.picked,
            locked: &entry.locked,
            sort: entry.sort,
            saved: &entry.saved,
            merged: &data.merged,
            chapters: &data.requests,
            chapter_sources: &data.sources,
            scroll: &entry.scroll,
        })
    }

    fn clear_cursor(&mut self, slot: usize) {
        if self.cursor.is_some_and(|(i, _)| i == slot) {
            self.cursor = None;
        }
    }

    /// The planner is one keyboard sequence across the expanded tables.
    /// Scan from the current location, skipping locked or collapsed rows
    /// without flattening the tables into a second list.
    pub fn table_key(&mut self, key: &str) -> bool {
        if key == "space" {
            let Some((slot, row)) = self.cursor else {
                return false;
            };
            let Some(&index) = self.entries.get(slot).and_then(|e| e.shown.get(row)) else {
                return false;
            };
            self.toggle(slot, index);
            return true;
        }
        let backwards = matches!(key, "up" | "end");
        let cursor = self.cursor.filter(|_| !matches!(key, "home" | "end"));
        let mut slot = cursor.map_or_else(
            || {
                if backwards {
                    self.entries.len().saturating_sub(1)
                } else {
                    0
                }
            },
            |(slot, _)| slot,
        );
        while let Some(entry) = self.entries.get(slot) {
            if entry.open {
                let from = cursor.filter(|(i, _)| *i == slot).map(|(_, row)| row);
                let available = |&row: &usize| !entry.locked[entry.shown[row]];
                let n = entry.shown.len();
                let row = if backwards {
                    (0..from.unwrap_or(n).min(n)).rev().find(available)
                } else {
                    (from.map_or(0, |row| row + 1)..n).find(available)
                };
                if let Some(row) = row {
                    self.cursor = Some((slot, row));
                    if let Some((_, outer)) = &self.outer {
                        outer.scroll_to_reveal_item(slot + 1);
                    }
                    entry.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                    return true;
                }
            }
            if backwards {
                let Some(prev) = slot.checked_sub(1) else {
                    break;
                };
                slot = prev;
            } else {
                slot += 1;
            }
        }
        self.cursor.is_some()
    }

    pub fn toggle(&mut self, slot: usize, i: usize) {
        if let Some(entry) = self.entries.get_mut(slot)
            && entry.locked.get(i) == Some(&false)
            && !entry.picked.remove(&i)
        {
            entry.picked.insert(i);
        }
    }

    pub fn set_visible(&mut self, slot: usize, on: bool) {
        if let Some(entry) = self.entries.get_mut(slot) {
            for &i in &entry.shown {
                if on && !entry.locked[i] {
                    entry.picked.insert(i);
                } else {
                    entry.picked.remove(&i);
                }
            }
        }
    }

    pub fn sort(&mut self, slot: usize, order: (SortKey, bool), cx: &App) {
        self.clear_cursor(slot);
        if let Some(entry) = self.entries.get_mut(slot) {
            entry.sort = order;
            if let Some(fields) = &entry.fields {
                entry.project(&fields.filter.read(cx).value());
            }
        }
    }
}

impl Point {
    pub fn open_download_plan(&mut self, ids: Vec<String>) {
        let mut seen = HashSet::new();
        let mut entries = ids
            .iter()
            .filter_map(|id| self.db.find(id))
            .filter(|b| !b.is_imported() && seen.insert(&b.id))
            .map(|b| Entry {
                id: b.id.clone(),
                title: b.title.clone(),
                open: false,
                listing: None,
                locked: Vec::new(),
                saved: HashMap::new(),
                picked: BTreeSet::new(),
                shown: vec![],
                available: 0,
                sort: (SortKey::Number, true),
                fields: None,
                scroll: UniformListScrollHandle::new(),
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            return;
        }
        if let [entry] = entries.as_mut_slice() {
            entry.open = true;
        }
        self.planner.close();
        self.planner.generation += 1;
        let cancel = CancelFlag::new();
        let ids = entries.iter().map(|e| e.id.clone()).collect();
        let request = Command::PlanChapters(self.planner.generation, ids);
        if self.tx.try_send((request, cancel.clone())).is_err() {
            for entry in &mut entries {
                entry.listing = Some(Err("The catalog engine is not running.".into()));
            }
        }
        self.planner.entries = entries;
        self.planner.cancel = Some(cancel);
        self.go(Planner);
    }

    pub fn plan_listing(&mut self, generation: u64, id: &str, result: anyhow::Result<Listing>) {
        if self.page != Planner || self.planner.generation != generation {
            return;
        }
        let Some(entry) = self
            .planner
            .entries
            .iter_mut()
            .find(|e| e.id == id && e.listing.is_none())
        else {
            return;
        };
        entry.listing = Some(result.map_err(|e| format!("{e:#}")));
        entry.refresh(&self.db, &self.queue);
        if !entry.saved.is_empty() {
            entry.choose(usize::MAX);
        }
        if entry.open {
            entry.project("");
        }
    }

    pub fn commit_download_plan(&mut self, quality: Option<library::PageQuality>) {
        let mut series = 0;
        let mut chapters = 0;
        for mut entry in std::mem::take(&mut self.planner.entries) {
            if entry.picked.is_empty() {
                continue;
            }
            entry.refresh(&self.db, &self.queue);
            let Some(Ok(data)) = entry.listing else {
                continue;
            };
            let requests = data
                .requests
                .into_iter()
                .enumerate()
                .filter_map(|(i, r)| entry.picked.contains(&i).then_some(r))
                .collect::<Vec<_>>();
            if requests.is_empty() {
                continue;
            }
            let mut batch =
                transfers::batch(entry.title, requests, pipeline::SourceChoice::Adaptive);
            batch.quality = quality;
            batch.source_names = data
                .sources
                .into_iter()
                .map(|s| (s.source_id, s.source_name))
                .collect();
            let added = self.queue.add(batch);
            if added.chapters > 0 {
                series += 1;
                chapters += added.chapters;
            }
        }
        if chapters == 0 {
            self.success("Nothing new to download.");
            self.go(Library);
            return;
        }
        self.save_queue();
        self.success(format!(
            "Added {} from {series} series to the downloads.",
            quantity(chapters, "chapter")
        ));
        self.go(Tasks);
        self.start_next();
    }

    fn sync_plan_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let generation = self.planner.generation;
        for (slot, entry) in self.planner.entries.iter_mut().enumerate() {
            if !entry.open || entry.fields.is_some() || entry.loaded().is_none() {
                continue;
            }
            let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter chapters"));
            let range =
                cx.new(|cx| InputState::new(window, cx).placeholder("Range: 1-20, 25, 30-"));
            cx.subscribe(&filter, move |s, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && generation == s.planner.generation
                    && let Some(entry) = s.planner.entries.get_mut(slot)
                {
                    entry.project(&input.read(cx).value());
                    s.planner.clear_cursor(slot);
                    cx.notify()
                }
            })
            .detach();
            cx.subscribe(&range, move |s, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. })
                    && generation == s.planner.generation
                    && let Some(entry) = s.planner.entries.get_mut(slot)
                {
                    entry.apply_range(cx);
                    cx.notify()
                }
            })
            .detach();
            entry.fields = Some(Fields {
                filter,
                range,
                error: None,
            });
            entry.project("");
        }
    }

    fn plan_tools(&self, slot: usize, fields: &Fields, cx: &Context<Self>) -> Div {
        let mut tools = row().flex_wrap().gap(px(8.)).mb(px(10.)).child(
            row()
                .w(px(260.))
                .h(px(35.))
                .gap_1()
                .px(px(12.))
                .bg(rgb(SUB))
                .rounded(px(13.))
                .child(icon("list-filter", 0x817f7f, 16.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(move || format!("plan-{slot}-filter"))
                        .child(
                            Input::new(&fields.filter)
                                .appearance(false)
                                .cleanable(true)
                                .text_color(rgb(INK)),
                        ),
                ),
        );
        if self.planner.entries[slot].available > 0 {
            let range = row()
                .gap(px(6.))
                .child(
                    div()
                        .debug_selector(move || format!("plan-{slot}-range"))
                        .w(px(190.))
                        .h(px(35.))
                        .px_2()
                        .bg(rgb(SUB))
                        .rounded(px(13.))
                        .child(
                            Input::new(&fields.range)
                                .appearance(false)
                                .text_color(rgb(INK)),
                        ),
                )
                .child(
                    button(cx, "Select", false, move |s, cx| {
                        s.planner.entries[slot].apply_range(cx)
                    })
                    .debug_selector(move || format!("plan-{slot}-select"))
                    .text_size(px(13.05))
                    .font_weight(FontWeight::MEDIUM),
                );
            tools = tools.child(range).children(
                [
                    ("All new", "all", usize::MAX),
                    ("Latest 10", "latest", 10),
                    ("None", "none", 0),
                ]
                .into_iter()
                .map(|(text, id, n)| {
                    button(cx, text, false, move |s, _| {
                        s.planner.entries[slot].choose(n)
                    })
                    .debug_selector(move || format!("plan-{slot}-{id}"))
                    .text_size(px(13.05))
                    .font_weight(FontWeight::MEDIUM)
                }),
            );
        }
        tools
    }

    fn plan_section(
        &self,
        slot: usize,
        w: f32,
        h: f32,
        files: &library::LibraryFiles,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let entry = &self.planner.entries[slot];
        let summary = div()
            .text_color(rgb(0x817f7f))
            .text_size(px(12.47))
            .line_height(px(15.));
        let caption = match &entry.listing {
            None => summary
                .debug_selector(move || format!("plan-loading-{slot}"))
                .child(
                    row()
                        .gap_2()
                        .child(illustrations::loader(self.sprite_time(), 28.))
                        .child("Loading chapters…"),
                ),
            Some(Err(msg)) => summary
                .debug_selector(move || format!("plan-error-{slot}"))
                .child(msg.clone()),
            Some(Ok(data)) => {
                let mut message = format!(
                    "{} of {}",
                    quantity(entry.available, "new chapter"),
                    data.requests.len()
                );
                if !entry.picked.is_empty() {
                    message.push_str(&format!(" · {} chosen", entry.picked.len()))
                }
                summary.child(message)
            }
        };
        let head = row()
            .gap(px(12.))
            .child(
                illustrations::cover(files.cover_path(&entry.id))
                    .w(px(42.))
                    .h(px(63.))
                    .rounded(px(6.)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_0()
                    .child(
                        div()
                            .line_height(px(18.))
                            .text_size(px(14.79))
                            .font_weight(FontWeight::BOLD)
                            .child(entry.title.clone()),
                    )
                    .child(caption),
            )
            .when(entry.loaded().is_some(), |r| {
                r.child(
                    row()
                        .id(("plan-toggle", slot))
                        .debug_selector(move || format!("plan-toggle-{slot}"))
                        .w(px(48.))
                        .h(px(34.))
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|el| el.bg(rgb(THIRD)))
                        .tooltip({
                            let title = if entry.open {
                                "Hide the chapters"
                            } else {
                                "Show the chapters"
                            };
                            move |w, cx| gpui_component::tooltip::Tooltip::new(title).build(w, cx)
                        })
                        .child(icon(
                            if entry.open {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            0x817f7f,
                            16.,
                        ))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let entry = &mut s.planner.entries[slot];
                            entry.open = !entry.open;
                            s.planner.clear_cursor(slot);
                            cx.notify();
                        })),
                )
            });
        let mut section = col()
            .id(("plan-section", slot))
            .debug_selector(move || format!("plan-section-{slot}"))
            .gap_0()
            .py(px(14.))
            .flex_none()
            .border_t_1()
            .border_color(rgb(THIRD))
            .child(head);
        if entry.open
            && let Some(fields) = &entry.fields
            && let Some(grid) = self.planner.grid(slot, self)
        {
            section = section.child(self.plan_tools(slot, fields, cx));
            if let Some(error) = &fields.error {
                section = section.child(
                    div()
                        .debug_selector(move || format!("plan-{slot}-range-error"))
                        .text_size(px(12.47))
                        .text_color(rgb(0xf08585))
                        .mb(px(8.))
                        .child(error.clone()),
                );
            }
            if grid.shown.is_empty() {
                section = section.child(div().text_color(rgb(0x817f7f)).child(format!(
                    "Nothing matches “{}”. Try fewer words.",
                    fields.filter.read(cx).value()
                )));
            } else {
                let height = (h - 420.)
                    .max(280.)
                    .min(38. + 42. * grid.shown.len() as f32);
                section = section.child(grid.render(w < 975., height - 2., cx));
            }
        }
        section
    }

    fn plan_header(cx: &Context<Self>) -> Div {
        let back = row()
            .id("plan-back")
            .debug_selector(|| "plan-back".into())
            .cursor_pointer()
            .rounded_full()
            .px(px(16.))
            .h(px(34.))
            .gap(px(8.))
            .text_color(rgb(0x817f7f))
            .text_size(px(13.05))
            .font_weight(FontWeight::MEDIUM)
            .hover(|e| e.bg(rgb(THIRD)).text_color(rgb(INK)))
            .child(icon("arrow-left", 0x817f7f, 14.))
            .child("Library")
            .on_click(cx.listener(|s, _, _, cx| {
                s.go(Library);
                cx.notify();
            }));
        let help = "Tick the chapters you want from each series. They go to the download queue and download one series after another.";
        col()
            .pt(px(28.))
            .gap_0()
            .debug_selector(|| "plan-header".into())
            .child(row().mb(px(6.)).child(back))
            .child(
                label("Choose what to download")
                    .text_size(px(27.55))
                    .line_height(px(35.))
                    .mb(px(4.)),
            )
            .child(
                div()
                    .line_height(px(21.))
                    .text_color(rgb(0x817f7f))
                    .mb(px(10.))
                    .child(help),
            )
    }

    pub fn planner_page(
        &mut self,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.sync_plan_fields(window, cx);
        let files = service::files(&service::paths(), &self.settings);
        let count = self.planner.entries.len() + 1;
        let (width, outer) = self
            .planner
            .outer
            .get_or_insert_with(|| (0., ListState::new(0, ListAlignment::Top, px(120.))));
        if *width != w || outer.item_count() != count {
            *width = w;
            finder::seed_page(outer, count, px(92.), window, cx);
        }
        let gutter = if outer.content_size().height > px(h) {
            12.
        } else {
            0.
        };
        let margin = ((w - gutter - 1560.) * 0.5).max(36.);
        let sections = list(
            outer.clone(),
            cx.processor(move |s, i: usize, window, cx| {
                let container = div().w_full().pl(px(margin)).pr(px(margin + gutter));
                if i == 0 {
                    return container.child(Self::plan_header(cx)).into_any_element();
                }
                let slot = i - 1;
                if s.planner.entries[slot].listing.is_none()
                    && s.settings.animations == library::Animations::Clean
                {
                    window.request_animation_frame();
                }
                container
                    .child(s.plan_section(slot, w, h, &files, cx))
                    .when(i + 1 == count, |e| {
                        e.pb(px(if w <= 1100. { 166. } else { 140. }))
                    })
                    .into_any_element()
            }),
        )
        .size_full();
        div()
            .size_full()
            .relative()
            .child(sections)
            .child(page_scrollbar("plan-scroll", outer, window.viewport_size()))
    }

    pub fn planner_actions(&self, w: f32, cx: &Context<Self>) -> Div {
        let entries = &self.planner.entries;
        let n: usize = entries.iter().map(|e| e.picked.len()).sum();
        let count = entries.iter().filter(|e| !e.picked.is_empty()).count();
        let message = if count > 0 {
            format!("from {count} of {} series", entries.len())
        } else if entries.iter().any(|e| e.listing.is_none()) {
            "Loading the chapter lists…".into()
        } else {
            "Tick some chapters".into()
        };
        let summary = col()
            .gap_0()
            .mr(px(6.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(18.))
                    .child(format!("{} chosen", quantity(n, "chapter"))),
            )
            .child(
                div()
                    .text_size(px(12.47))
                    .line_height(px(16.))
                    .text_color(rgb(0x817f7f))
                    .child(message),
            );
        let add = button_base(cx, "plan-add", true, move |s, _| {
            if n > 0 {
                s.ask_download(format!("{} from {count} series", quantity(n, "chapter")))
            }
        })
        .debug_selector(|| "plan-add".into())
        .tooltip(|w, cx| gpui_component::tooltip::Tooltip::new("Add to downloads").build(w, cx))
        .gap(px(8.))
        .h(px(38.))
        .px(px(if w < 1700. { 12. } else { 18. }))
        .text_size(px(13.775))
        .font_weight(FontWeight::SEMIBOLD)
        .child(icon("download", DARK, 16.))
        .when(w >= 1700., |el| el.child("Add to downloads"))
        .disabled(n == 0);
        self.action_bar(w).child(summary).child(
            row()
                .gap(px(10.))
                .child(modal_button(
                    cx,
                    "plan-cancel",
                    "Cancel",
                    Tone::Normal,
                    |s, _| s.go(Library),
                ))
                .child(add),
        )
    }
}
