//! Native Search controls and the virtualized results grid.
use super::*;
use catalog_search::{Key, Update, saved_sources};
use illustrations::icon;
use scene::*;
use search_rules::{
    COMMON_GENRES, ExplicitFilter, SERIES_TYPES, SearchFilters, SearchSort, sorted_order,
};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Sort,
    Filters,
    Sources,
}

pub struct Finder {
    pub sources: Vec<catalog::Source>,
    pub health: library::HealthDb,
    pub results: Vec<search::RankedSeries>,
    pub order: Vec<usize>,
    pub submitted: String,
    pub filters: SearchFilters,
    pub sort: SearchSort,
    tags: HashMap<Key, Vec<String>>,
    find: Entity<InputState>,
    menu: Option<Menu>,
    changed: bool,
    over: bool,
    focus: bool,
    transition: Option<(Instant, f32)>,
    generation: u64,
    flag: CancelFlag,
    answered: usize,
    total: usize,
    failures: Vec<String>,
    checking: bool,
    error: Option<String>,
    list: UniformListScrollHandle,
}
impl Finder {
    pub fn new(window: &mut Window, cx: &mut Context<Point>) -> Self {
        let find =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a source or a language"));
        cx.subscribe(&find, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        Self {
            sources: vec![],
            health: Default::default(),
            results: vec![],
            order: vec![],
            submitted: String::new(),
            filters: Default::default(),
            sort: Default::default(),
            tags: Default::default(),
            find,
            menu: None,
            changed: false,
            over: false,
            focus: false,
            transition: None,
            generation: 0,
            flag: CancelFlag::new(),
            answered: 0,
            total: 0,
            failures: vec![],
            checking: false,
            error: None,
            list: UniformListScrollHandle::new(),
        }
    }
    pub fn reorder(&mut self) {
        self.order = sorted_order(&self.results, self.sort);
        if self.filters.is_empty() {
            return;
        }
        self.order.retain(|&i| {
            let key = self.results[i].best().candidate.key();
            let adult = self.sources.iter().any(|s| s.id == key.0 && s.is_nsfw);
            self.filters
                .allows(self.tags.get(&key).map(Vec::as_slice), adult)
        });
    }
    fn progress(&self, animate: bool) -> f32 {
        let target = f32::from(self.over || self.focus || self.menu.is_some());
        if animate && let Some((since, from)) = self.transition {
            return from
                + (target - from)
                    * ease(since.elapsed().as_secs_f32() / 0.34, [0.25, 0.1, 0.25, 1.]);
        }
        target
    }
    fn set(&mut self, change: impl FnOnce(&mut Self)) {
        let old = self.progress(false);
        let from = self.progress(true);
        change(self);
        if old != self.progress(false) {
            self.transition = Some((Instant::now(), from))
        }
    }
    pub fn focus(&mut self, on: bool) {
        self.set(|s| s.focus = on)
    }
    pub fn dismiss(&mut self) {
        self.menu = None;
        self.transition = None;
        self.over = false;
        self.focus = false;
    }
    fn reset(&mut self) {
        self.menu = None;
        self.flag.cancel();
        self.flag = CancelFlag::new();
        self.generation += 1;
        self.results.clear();
        self.order.clear();
        self.tags.clear();
        self.submitted.clear();
        self.failures.clear();
        self.error = None;
        self.answered = 0;
        self.total = 0;
        self.checking = false;
        self.list.scroll_to_item(0, ScrollStrategy::Top);
    }
}
fn toggle(list: &mut Vec<String>, value: &str) {
    if let Some(i) = list.iter().position(|v| v == value) {
        list.remove(i);
    } else {
        list.push(value.into())
    }
}

impl Point {
    pub fn refresh_search_sources(&self) {
        let _ = self.tx.try_send((Command::Discover, CancelFlag::new()));
    }
    pub fn update_search(&mut self, generation: u64, update: Update, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        if f.generation != generation {
            return;
        }
        match update {
            Update::Results(ranked, answered, total, failures) => {
                f.results = ranked;
                f.answered = answered;
                f.total = total;
                f.failures = failures;
                f.reorder();
            }
            Update::Tags(items) => {
                f.tags.extend(items);
                if !f.filters.is_empty() {
                    f.reorder()
                }
            }
            Update::Finished(result) => {
                f.checking = false;
                if let Err(e) = result {
                    f.error = Some(e.to_string())
                }
            }
        }
        cx.notify()
    }
    pub fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().trim().to_owned();
        self.finder.reset();
        for image in self.covers.drain().filter_map(|(_, data)| data) {
            ImageSource::from(image).remove_asset(cx)
        }
        if self.page != Search {
            self.go(Search)
        }
        if text.is_empty() {
            self.motion.results = None;
            self.started = Instant::now();
            return;
        }
        if !self.installed {
            self.go(Sources);
            self.status = "Set up a source before searching. Your query will be kept.".into();
            return;
        }
        self.motion.results = Some(Instant::now());
        let f = &mut self.finder;
        f.checking = true;
        f.submitted = text.clone();
        if self
            .tx
            .try_send((Command::Search(f.generation, text), f.flag.clone()))
            .is_err()
        {
            f.checking = false;
            f.error = Some("Service unavailable".into())
        }
    }
    fn close_search_menu(&mut self, cx: &mut Context<Self>) {
        self.finder.set(|f| f.menu = None);
        if std::mem::take(&mut self.finder.changed) {
            self.save();
            if !self.finder.submitted.is_empty() {
                self.search(cx)
            }
        }
        cx.notify()
    }
    pub fn escape_search(&mut self, cx: &mut Context<Self>) -> bool {
        if self.finder.menu.is_none() {
            return false;
        }
        self.close_search_menu(cx);
        true
    }
    pub fn search_motion(&self, window: &mut Window) {
        if self.settings.animations == library::Animations::Clean
            && self
                .finder
                .transition
                .is_some_and(|(at, _)| at.elapsed().as_secs_f32() < 0.34)
        {
            window.request_animation_frame()
        }
    }
    fn menu_button(
        &self,
        id: &'static str,
        text: String,
        menu: Menu,
        reveal: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let enabled = menu != Menu::Sources || !self.finder.sources.is_empty();
        let color = if menu == Menu::Sources { INK } else { 0x817f7f };
        row()
            .id(id)
            .debug_selector(move || id.into())
            .flex_none()
            .rounded(px(13.))
            .h(px(29.))
            .gap(px(7.))
            .bg(rgb(if menu == Menu::Sources {
                0x2a211d
            } else {
                THIRD
            }))
            .text_color(rgb(color))
            .text_size(px(14.))
            .overflow_hidden()
            .whitespace_nowrap()
            .opacity(reveal * if enabled { 1. } else { 0.45 })
            .max_w(px(240. * reveal))
            .px(px(12. * reveal))
            .mr(px(-14. * (1. - reveal)))
            .child(text)
            .child(icon("chevron-down", color, 13.))
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(|el| el.bg(rgb(0x52413a)).text_color(rgb(INK)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let prev = s.finder.menu;
                        if prev.is_some() {
                            s.close_search_menu(cx)
                        }
                        if prev != Some(menu) {
                            s.finder.set(|f| f.menu = Some(menu))
                        }
                        cx.notify()
                    }))
            })
    }
    pub fn search_pills(&self, cx: &Context<Self>) -> Div {
        let f = &self.finder;
        let p = f.progress(self.settings.animations == library::Animations::Clean);
        let mut pills = row()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap(px(14.))
            .child(self.menu_button(
                "search-sort",
                format!("Sort: {}", f.sort.label()),
                Menu::Sort,
                1.,
                cx,
            ));
        let included = f
            .sources
            .iter()
            .filter(|s| !self.settings.search_excluded_sources.contains(&s.id))
            .collect::<Vec<_>>();
        let chosen = f.filters.labels().len();
        let total = f.sources.len();
        let sources = if total == 0 {
            "Sources".into()
        } else if included.len() == total {
            format!("{total} Sources")
        } else {
            format!("{} of {total} Sources", included.len())
        };
        let filter = if chosen == 0 {
            "Filters".into()
        } else {
            format!("Filters ({chosen})")
        };
        let folded = |name: String, source: bool| {
            div()
                .max_w(px(230. * (1. - p)))
                .h(px(29.))
                .rounded(px(13.))
                .truncate()
                .bg(rgb(if source { 0x2a211d } else { THIRD }))
                .text_color(rgb(if source { INK } else { 0x817f7f }))
                .px(px(12. * (1. - p)))
                .mr(px(-14. * p))
                .text_size(px(14.))
                .line_height(px(29.))
                .opacity(1. - p)
                .child(name)
        };
        if p > 0. {
            pills = pills.child(self.menu_button("search-filters", filter, Menu::Filters, p, cx))
        }
        if p < 1. {
            pills = pills.children(
                f.filters
                    .pills()
                    .into_iter()
                    .map(|name| folded(name, false)),
            )
        }
        if p > 0. {
            pills = pills.child(self.menu_button("search-sources", sources, Menu::Sources, p, cx))
        }
        if p < 1. {
            pills = pills.children(included.into_iter().map(|s| folded(s.name.clone(), true)))
        }
        pills
    }
    pub fn search_container(&self, form: Div, w: f32, h: f32, cx: &Context<Self>) -> Stateful<Div> {
        let mut form = form
            .id("search-container")
            .flex_none()
            .on_hover(cx.listener(|s, over, _, cx| {
                s.finder.set(|f| f.over = *over);
                cx.notify()
            }))
            .when(self.finder.focus, |el| {
                el.relative().mt(px(-2.)).mb(px(2.)).shadow_xl()
            });
        if let Some(menu) = self.finder.menu {
            let content = match menu {
                Menu::Sort => self.sort_menu(cx),
                Menu::Filters => self.filter_menu(cx),
                Menu::Sources => self.source_menu(h, cx),
            };
            let width = if menu == Menu::Sort {
                226.
            } else {
                480_f32.min(w - 32.)
            };
            let popup = content
                .id("search-menu")
                .on_mouse_down_out(cx.listener(|s, _, _, cx| s.close_search_menu(cx)))
                .occlude()
                .w(px(width))
                .max_h(px((h - 40.).min(560.)))
                .overflow_y_scroll()
                .p_3()
                .bg(rgb(DARK))
                .rounded(px(18.))
                .border_1()
                .border_color(rgb(THIRD))
                .shadow_lg();
            form = form.child(
                div().absolute().left(px(14.)).top_full().child(
                    deferred(
                        anchored()
                            .offset(point(px(0.), px(6.)))
                            .snap_to_window_with_margin(px(12.))
                            .child(popup),
                    )
                    .with_priority(2),
                ),
            );
        }
        form
    }
    fn sort_menu(&self, cx: &Context<Self>) -> Div {
        col()
            .gap_1()
            .children(SearchSort::ALL.into_iter().map(|sort| {
                let key = sort.key();
                row()
                    .id(key)
                    .debug_selector(move || format!("search-sort-{key}"))
                    .w_full()
                    .h(px(36.))
                    .justify_between()
                    .rounded_lg()
                    .px_3()
                    .cursor_pointer()
                    .hover(|r| r.bg(rgb(SUB)))
                    .child(sort.label())
                    .when(self.finder.sort == sort, |el| {
                        el.child(icon("check", INK, 14.))
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.finder.sort = SearchSort::from_key(key);
                        s.finder.reorder();
                        s.close_search_menu(cx)
                    }))
            }))
    }
    fn filter_menu(&self, cx: &Context<Self>) -> Div {
        let f = &self.finder.filters;
        let mut menu = col().gap_3();
        for (i, title) in ["Type", "Explicit content", "Genre"]
            .into_iter()
            .enumerate()
        {
            menu = menu.child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(
                        button_base(cx, format!("filter-clear-{i}"), false, move |s, _| {
                            let filters = &mut s.finder.filters;
                            match i {
                                0 => filters.types.clear(),
                                1 => filters.explicit = ExplicitFilter::Show,
                                _ => filters.genres.clear(),
                            }
                            s.finder.reorder()
                        })
                        .h(px(24.))
                        .text_size(px(12.))
                        .child("Clear"),
                    ),
            );
            let mut options = row().flex_wrap().gap(px(6.));
            if i == 1 {
                for (value, name) in [
                    (ExplicitFilter::Show, "Show"),
                    (ExplicitFilter::Hide, "Hide"),
                    (ExplicitFilter::Only, "Only"),
                ] {
                    options = options.child(
                        button(cx, name, f.explicit == value, move |s, _| {
                            s.finder.filters.explicit = value;
                            s.finder.reorder()
                        })
                        .h(px(29.))
                        .px_3()
                        .debug_selector(move || format!("filter-{name}")),
                    )
                }
            } else {
                let (choices, selected, all) = if i == 0 {
                    (&SERIES_TYPES[..], &f.types, "All types")
                } else {
                    (&COMMON_GENRES[..], &f.genres, "All genres")
                };
                for &word in std::iter::once(&all).chain(choices) {
                    let active = if word == all {
                        selected.is_empty()
                    } else {
                        selected.iter().any(|v| v == word)
                    };
                    options = options.child(
                        button(cx, word, active, move |s, _| {
                            let filter = &mut s.finder.filters;
                            let list = if i == 0 {
                                &mut filter.types
                            } else {
                                &mut filter.genres
                            };
                            if word == all {
                                list.clear()
                            } else {
                                toggle(list, word)
                            }
                            s.finder.reorder()
                        })
                        .h(px(29.))
                        .px_3()
                        .debug_selector(move || format!("filter-{word}")),
                    )
                }
            }
            menu = menu.child(options.flex_none())
        }
        menu.child(
            row()
                .justify_between()
                .child(button(cx, "Clear all", false, |s, _| {
                    s.finder.filters = Default::default();
                    s.finder.reorder()
                }))
                .child(
                    button(cx, "Done", true, Self::close_search_menu)
                        .debug_selector(|| "filters-done".into()),
                ),
        )
    }
    fn source_menu(&self, h: f32, cx: &Context<Self>) -> Div {
        let f = &self.finder;
        let query = f.find.read(cx).value().trim().to_lowercase();
        let mut quick = row().gap_2();
        for (i, name) in ["All", "None", "Tested OK"].into_iter().enumerate() {
            quick =
                quick.child(
                    button(cx, name, false, move |s, _| {
                        s.settings.search_excluded_sources =
                            s.finder
                                .sources
                                .iter()
                                .filter(|source| {
                                    i == 1
                                        || (i == 2
                                            && !s.finder.health.latest(&source.id).is_some_and(
                                                |t| t.verdict == library::Verdict::Pass,
                                            ))
                                })
                                .map(|source| source.id.clone())
                                .collect();
                        s.finder.changed = true;
                    })
                    .debug_selector(move || format!("source-{i}")),
                )
        }
        let mut list = col()
            .gap_1()
            .max_h(px((h * 0.32).min(320.)))
            .id("installed-list")
            .overflow_y_scroll();
        let mut count = 0;
        for (i, source) in f.sources.iter().enumerate() {
            if !query.is_empty()
                && !source.name.to_lowercase().contains(&query)
                && !source.lang.to_lowercase().contains(&query)
            {
                continue;
            }
            let id = source.id.clone();
            let included = !self.settings.search_excluded_sources.contains(&id);
            let verdict = f
                .health
                .latest(&id)
                .map(|t| wording::verdict_label(t.verdict));
            list = list.child(
                row()
                    .id(("source", i))
                    .debug_selector(move || format!("source-row-{i}"))
                    .cursor_pointer()
                    .px_2()
                    .h(px(38.))
                    .flex_none()
                    .rounded_lg()
                    .hover(|r| r.bg(rgb(SUB)))
                    .child(
                        div()
                            .size(px(17.))
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(INK))
                            .when(included, |box_| {
                                box_.bg(rgb(INK)).child(icon("check", DARK, 15.))
                            }),
                    )
                    .child(div().flex_1().truncate().child(source.name.clone()))
                    .child(source.lang.clone())
                    .children(verdict)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        toggle(&mut s.settings.search_excluded_sources, &id);
                        s.finder.changed = true;
                        cx.notify()
                    })),
            );
            count += 1;
        }
        if count == 0 {
            list = list.child("No source matches that.")
        }
        col()
            .child(quick)
            .child(Input::new(&f.find).cleanable(true))
            .child(list)
            .child(
                row().justify_end().child(
                    button(cx, "Done", true, Self::close_search_menu)
                        .debug_selector(|| "sources-done".into()),
                ),
            )
    }
}

impl Point {
    pub fn keep_result(
        &self,
        title: String,
        sources: Vec<library::SavedSource>,
        total: Option<usize>,
    ) {
        let _ = self.tx.try_send((
            Command::SaveResult(title, sources, total),
            CancelFlag::new(),
        ));
    }
    fn result_card(
        &mut self,
        i: usize,
        order: usize,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hit = &self.finder.results[i];
        let mut picture = div()
            .w_full()
            .h(px(width * 1.5))
            .rounded_t(px(25.))
            .flex_none()
            .bg(rgb(SUB))
            .overflow_hidden();
        if let Some(url) = hit
            .members
            .iter()
            .find_map(|m| m.candidate.thumbnail.as_ref())
        {
            if !self.covers.contains_key(url) {
                if self.covers.len() >= 96
                    && let Some(old) = self.covers.keys().next().cloned()
                    && let Some(Some(data)) = self.covers.remove(&old)
                {
                    ImageSource::from(data).remove_asset(cx)
                }
                self.covers.insert(url.clone(), None);
                let _ = self
                    .tx
                    .try_send((Command::Cover(url.clone()), CancelFlag::new()));
            }
            if let Some(Some(image)) = self.covers.get(url) {
                picture = picture.child(
                    img(image.clone())
                        .size_full()
                        .rounded_t(px(25.))
                        .object_fit(ObjectFit::Cover),
                )
            }
        }
        let in_library = self.db.find(&library::series_id(&hit.title)).is_some();
        let info = hit.best().enrichment.as_ref();
        let total = info.and_then(|e| e.chapter_count);
        let updated = info
            .and_then(|e| e.latest_upload_ms)
            .filter(|v| *v > 0)
            .map(|v| wording::ago(service::now(), v as u64 / 1000));
        let fact = |s: String| {
            div()
                .px(px(10.))
                .py(px(3.))
                .rounded(px(13.))
                .bg(rgb(SUB))
                .whitespace_nowrap()
                .text_size(px(12.))
                .child(s)
        };
        let facts = row()
            .gap(px(6.))
            .flex_wrap()
            .when_some(total, |r, n| r.child(fact(quantity(n as usize, "chapter"))))
            .when_some(updated, |r, t| r.child(fact(format!("Updated {t}"))));
        let save = button_base(cx, format!("save-result-{i}"), !in_library, move |s, cx| {
            cx.stop_propagation();
            if let Some(hit) = s.finder.results.get(i) {
                s.keep_result(
                    hit.title.clone(),
                    saved_sources(hit, 8),
                    total.map(|n| n as usize),
                );
            }
        })
        .occlude()
        .debug_selector(move || format!("save-result-{i}"))
        .w_full()
        .px_0()
        .gap(px(9.))
        .h(px(35.))
        .text_size(px(17.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .when(in_library, |b| b.border_2().border_color(rgb(INK)))
        .child(icon(
            if in_library {
                "bookmark-check"
            } else {
                "bookmark-plus"
            },
            if in_library { INK } else { THIRD },
            16.,
        ))
        .child(if in_library {
            "In library"
        } else {
            "Add to library"
        });
        let card = col()
            .id(("result", i))
            .debug_selector(move || format!("result-{i}"))
            .gap_0()
            .w(px(width))
            .flex_none()
            .cursor_pointer()
            .rounded(px(25.))
            .overflow_hidden()
            .bg(rgb(THIRD))
            .child(picture)
            .child(
                col()
                    .px(px(15.))
                    .pt_3()
                    .gap_2()
                    .h(px(110.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(19.))
                            .line_clamp(2)
                            .child(hit.title.clone()),
                    )
                    .child(facts),
            )
            .child(div().px(px(13.)).pb(px(13.)).child(save))
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some(hit) = s.finder.results.get(i) {
                    s.send(
                        Command::Chapters(hit.title.clone(), saved_sources(hit, 8)),
                        "Loading chapters…",
                    );
                    cx.notify()
                }
            }));
        self.card_motion(i, order, card, cx)
    }
    pub fn results_grid(&self, w: f32, cx: &Context<Self>) -> Div {
        let f = &self.finder;
        let mut body = col().w_full().flex_1().min_h_0().pt(px(16.));
        if let Some(error) = &f.error {
            return body.child(row().child(error.clone()).child(button(
                cx,
                "Add sources",
                false,
                |s, _| s.go(Sources),
            )));
        }
        if f.checking && (f.total == 0 || f.answered < f.total) {
            body = body.child(if f.total == 0 {
                "Searching…".into()
            } else {
                format!("Searching · {} of {} sources", f.answered, f.total)
            });
        } else if !f.failures.is_empty() {
            body = body.child(format!("No answer from {}", f.failures.join(", ")));
        }
        if f.filters.needs_tags() && f.checking && f.tags.len() < f.results.len().min(150) {
            body = body.child("Checking genres…")
        }
        if f.order.is_empty() {
            return if !f.results.is_empty() {
                body.child("No results match the filters.")
            } else if f.checking {
                body
            } else {
                body.child(format!("No results for “{}”.", f.submitted))
            };
        }
        let columns = (((w - 72. + 22.) / 212.) as usize).max(1);
        let width = (w - 72. + 22.) / columns as f32 - 22.;
        body.child(
            uniform_list(
                "results",
                f.order.len().div_ceil(columns),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|line| {
                            let mut cards = row().gap(px(22.)).pt(px(6.)).pb(px(20.));
                            for order in
                                line * columns..((line + 1) * columns).min(s.finder.order.len())
                            {
                                cards = cards.child(s.result_card(
                                    s.finder.order[order],
                                    order,
                                    width,
                                    cx,
                                ))
                            }
                            cards
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.finder.list)
            .flex_1(),
        )
    }
}
