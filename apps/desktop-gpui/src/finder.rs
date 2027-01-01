//! Native Search controls and the virtualized results grid.
use super::*;
use catalog_search::{Key, Update, saved_sources};
use illustrations::icon;
use scene::*;
use search_rules::{
    COMMON_GENRES, ExplicitFilter, SERIES_TYPES, SearchFilters, SearchSort, sorted_order,
};
use std::{cell::Cell, collections::HashMap, rc::Rc};

mod panels;

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Sort,
    Filters,
    Sources,
}

#[derive(Default, PartialEq)]
enum Availability {
    #[default]
    Unknown,
    NoSources,
    NoneSelected,
    Ready,
}

pub struct Finder {
    availability: Availability,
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
    sort_cursor: select::Cursor,
    menu_focus: [FocusHandle; 3],
    pub(super) submit_focus: FocusHandle,
    pub(super) select_query: bool,
    autofocus: bool,
    pristine: bool,
    menu_anchor: Rc<Cell<gpui::Point<Pixels>>>,
    panel_scroll: ScrollHandle,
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
    pub(super) list: ListState,
    grid_width: f32,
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
            sort_cursor: select::Cursor::new(0),
            submit_focus: cx.focus_handle().tab_stop(true),
            autofocus: true,
            pristine: true,
            select_query: false,
            menu_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            menu_anchor: Rc::default(),
            panel_scroll: ScrollHandle::new(),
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
            grid_width: 0.,
            list: ListState::new(0, ListAlignment::Top, px(160.)),
            availability: Default::default(),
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
    pub fn engage(&mut self) -> bool {
        std::mem::take(&mut self.pristine)
    }

    pub fn focus(&mut self, query: bool, window: &Window, cx: &App) {
        // WebKit accepts typing on launch but leaves the source chips
        // visible until the window or query is first interacted with.
        self.pristine &= query && !window.is_window_active();
        let on = (query && !self.pristine)
            || self.menu_focus.iter().any(|f| f.is_focused(window))
            || self.submit_focus.is_focused(window)
            || self.find.read(cx).focus_handle(cx).is_focused(window);
        if on != self.focus {
            self.set(|s| s.focus = on)
        }
    }
    pub fn dismiss(&mut self) {
        self.menu = None;
        self.transition = None;
        self.select_query = false;
        self.autofocus = false;
        self.pristine = false;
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
        self.availability = Availability::Unknown;
        self.grid_width = 0.;
        self.list.reset(0);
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
    pub fn focus_search_box(&mut self) {
        if self.guard_editor(devices::Leave::SearchBox) {
            return;
        }
        self.finder.engage();
        self.finder.select_query = true;
        self.pick(Search);
    }

    /// Apply after the exit transition, once the input is mounted again.
    pub fn sync_query_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let select = std::mem::take(&mut self.finder.select_query);
        if std::mem::take(&mut self.finder.autofocus) || select {
            self.focus_page = false;
            self.query.update(cx, |field, cx| {
                field.focus(window, cx);
                if select {
                    field.select_all(window, cx);
                }
            });
        }
    }

    pub fn search_shortcut(&mut self, key: &Keystroke, window: &Window) -> bool {
        if self.page == Reader
            || self.dialogs.active()
            || self.pending.is_some()
            || self.download_prompt.is_some()
            || self.finder.menu.is_some()
            || self.close_prompt.is_some()
            || self.delivery.changed.is_some()
            || key.modifiers.alt
        {
            return false;
        }
        let command = key.modifiers.control || key.modifiers.platform;
        let shortcut = if command {
            key.key.eq_ignore_ascii_case("k")
        } else {
            key.key == "/" && !window.context_stack().iter().any(|c| c.contains("Input"))
        };
        if shortcut {
            self.focus_search_box();
        }
        shortcut
    }

    pub fn refresh_search_sources(&self) {
        let _ = self.tx.try_send((Command::Discover, CancelFlag::new()));
    }
    pub fn update_search(&mut self, generation: u64, update: Update, cx: &mut Context<Self>) {
        let f = &mut self.finder;
        if f.generation != generation {
            return;
        }
        match update {
            Update::NoSources => f.availability = Availability::NoSources,
            Update::NoneSelected => f.availability = Availability::NoneSelected,
            Update::Results(ranked, answered, total, failures) => {
                f.availability = Availability::Ready;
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
        self.run_search(self.query.read(cx).value().trim().to_owned(), cx)
    }
    pub(super) fn run_search(&mut self, text: String, cx: &mut Context<Self>) {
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
        if self.boot != BootState::Ready {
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
        if std::mem::take(&mut self.finder.changed) && !self.finder.submitted.is_empty() {
            // An unsubmitted edit must not replace the query behind these results.
            self.run_search(self.finder.submitted.clone(), cx);
        }
        cx.notify()
    }
    pub fn escape_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.finder.menu else {
            if self.query.read(cx).focus_handle(cx).is_focused(window) {
                self.query
                    .update(cx, |input, cx| input.set_value("", window, cx));
                window.focus(&self.page_focus, cx);
                cx.notify();
                return true;
            }
            return false;
        };
        window.focus(&self.finder.menu_focus[menu as usize], cx);
        self.close_search_menu(cx);
        true
    }
    pub fn search_motion(&self, window: &mut Window) {
        if self.settings.animations == library::Animations::Clean
            && (self
                .finder
                .transition
                .is_some_and(|(at, _)| at.elapsed().as_secs_f32() < 0.34)
                || (!self.finder.submitted.is_empty()
                    && self.finder.results.is_empty()
                    && self.finder.error.is_none()
                    && matches!(
                        self.finder.availability,
                        Availability::Ready | Availability::Unknown
                    ))
                || (self.finder.checking
                    && (self.finder.answered < self.finder.total
                        || self.finder.filters.needs_tags())))
        {
            window.request_animation_frame()
        }
    }
    pub fn search_pills(&self, window: &Window, cx: &Context<Self>) -> Div {
        let f = &self.finder;
        let p = f.progress(self.settings.animations == library::Animations::Clean);
        let mut pills = row()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap(px(14.))
            .child(self.sort_control(window, cx));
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
            format!("Filters · {chosen}")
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
            pills = pills.children(included.iter().map(|s| folded(s.name.clone(), true)))
        }
        if total > 0 && included.is_empty() {
            pills = pills.child(
                div()
                    .px(px(4.))
                    .py(px(5.))
                    .text_size(px(12.47))
                    .text_color(rgb(0x817f7f))
                    .child("No source is chosen. Point at the box and open the sources list."),
            );
        }
        pills
    }
    pub fn search_container(
        &self,
        form: Div,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let f = &self.finder;
        let raised = f.focus && f.menu.is_none();
        let active = f.focus || f.over || f.menu.is_some();
        let animate = |key, value: bool, w: &mut Window| {
            if self.settings.animations == library::Animations::Clean {
                animate_value(key, f32::from(value), 0.25, [0.25, 0.1, 0.25, 1.], w, cx)
            } else {
                f32::from(value)
            }
        };
        let lift = animate("query-lift", raised, window);
        let shade = animate("query-shadow", active, window);

        form.id("search-container")
            .capture_any_mouse_down(cx.listener(|s, _, _, cx| {
                if s.finder.engage() {
                    cx.notify();
                }
            }))
            .flex_none()
            .on_hover(cx.listener(|s, over, _, cx| {
                s.finder.set(|f| f.over = *over);
                cx.notify()
            }))
            .mt(px(-2. * lift))
            .mb(px(2. * lift))
            .shadow(vec![BoxShadow {
                inset: false,
                offset: point(px(0.), px(12. + 4. * shade)),
                blur_radius: px(16. + 4. * shade),
                spread_radius: px(0.),
                color: rgba((255. * (0.28 + 0.14 * shade)).round() as u32).into(),
            }])
    }
    pub fn search_sort_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.finder.menu != Some(Menu::Sort) {
            return false;
        }
        let labels = SearchSort::ALL.map(SearchSort::label);
        match self
            .finder
            .sort_cursor
            .key(key, &labels, cx.background_executor().now())
        {
            select::Action::Cancel => self.close_search_menu(cx),
            select::Action::Accept(i) => self.apply_search_sort(SearchSort::ALL[i], cx),
            select::Action::Move => cx.notify(),
        }
        true
    }

    fn apply_search_sort(&mut self, sort: SearchSort, cx: &mut Context<Self>) {
        self.finder.sort = sort;
        self.finder.reorder();
        self.close_search_menu(cx);
    }

    fn sort_control(&self, window: &Window, cx: &Context<Self>) -> Div {
        let label: SharedString = format!("Sort: {}", self.finder.sort.label()).into();
        let anchor = self.finder.menu_anchor.clone();
        let open = self.finder.menu.is_some();
        let view = cx.weak_entity();
        let mut control = col()
            .gap_0()
            .relative()
            .flex_none()
            .on_children_prepainted(move |rects, w, cx| {
                if let Some(b) = rects.first() {
                    let position = point(b.left(), b.bottom() + px(18.));
                    if anchor.replace(position) != position && open {
                        let view = view.clone();
                        w.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            })
            .child(self.menu_button("search-sort", label.to_string(), Menu::Sort, 1., cx));
        if self.finder.menu == Some(Menu::Sort) {
            let run = window.text_style().to_run(label.len());
            let text = window
                .text_system()
                .shape_line(label, px(14.), &[run], None);
            let width = (f32::from(text.width) + 43.).ceil().max(170.);
            let mut popup = select::surface(width)
                .debug_selector(|| "search-menu".into())
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.close_search_menu(cx);
                    cx.stop_propagation()
                }));
            for (i, sort) in SearchSort::ALL.into_iter().enumerate() {
                let key = sort.key();
                popup = popup.child(
                    select::option(
                        key,
                        format!("Sort: {}", sort.label()),
                        self.finder.sort_cursor.index == i,
                    )
                    .debug_selector(move || format!("search-sort-{key}"))
                    .on_hover(cx.listener(move |s, v, _, cx| {
                        if *v
                            && s.finder.menu == Some(Menu::Sort)
                            && s.finder.sort_cursor.index != i
                        {
                            s.finder.sort_cursor.index = i;
                            cx.notify()
                        }
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.apply_search_sort(SearchSort::from_key(key), cx)
                    })),
                );
            }
            control = control.child(reader_menu(popup, 0.));
        }
        control
    }
    pub fn keep_result(
        &self,
        title: String,
        sources: Vec<library::SavedSource>,
        total: Option<usize>,
    ) {
        let _ = self.tx.try_send((
            Command::SaveResult {
                title,
                sources,
                count: total,
                announce: true,
            },
            CancelFlag::new(),
        ));
    }
    fn result_card(
        &mut self,
        i: usize,
        width: f32,
        height: Pixels,
        motion: card::Card,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let scale = motion.scale;
        let hit = &self.finder.results[i];
        let mut art = None;
        let mut picture = div()
            .w_full()
            .h(px(width * 1.5 * scale))
            .rounded_t(px(25. * scale))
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
                art = Some(illustrations::cover(image.clone()).size_full());
            }
        }
        picture = picture.child(
            art.unwrap_or_else(illustrations::placeholder)
                .rounded_t(px(25. * scale)),
        );
        let in_library = self.db.find(&library::series_id(&hit.title)).is_some();
        let info = hit.best().enrichment.as_ref();
        let total = info.and_then(|e| e.chapter_count);
        let updated = info
            .and_then(|e| e.latest_upload_ms)
            .filter(|v| *v > 0)
            .map(|v| wording::ago(service::now(), v as u64 / 1000));
        let fact = |s: String| {
            div()
                .px(px(10. * scale))
                .py(px(3. * scale))
                .rounded(px(13. * scale))
                .bg(rgb(SUB))
                .whitespace_nowrap()
                .text_size(px(12. * scale))
                .line_height(px(15. * scale))
                .font_weight(FontWeight::MEDIUM)
                .child(s)
        };
        let facts = row()
            .gap(px(6. * scale))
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
        .effect(button::Effect::Save { saved: in_library })
        .tooltip(tip(if in_library {
            "It is in your library"
        } else {
            "Keep it in your library without opening it"
        }))
        .debug_selector(move || format!("save-result-{i}"))
        .w_full()
        .px_0()
        .gap(px(9. * scale))
        .h(px(35. * scale))
        .text_size(px(17. * scale))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(if in_library { INK } else { THIRD }))
        .whitespace_nowrap()
        .when(in_library, |b| b.bg(transparent_black()))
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
            .role(Role::Button)
            .aria_label(hit.title.clone())
            .tab_index(0)
            .focus_visible(button::focus_outline)
            .debug_selector(move || format!("result-{i}"))
            .gap_0()
            .w(px(width * scale))
            .when(scale != 1. && height > px(0.), |el| {
                let inset = (1. - scale) * 0.5;
                el.mx(px(width * inset))
                    .my(height * inset)
                    .h(height * scale)
            })
            .relative()
            .flex_none()
            .cursor_pointer()
            .rounded(px(25. * scale))
            .overflow_hidden()
            .bg(rgb(THIRD))
            .child(picture)
            .child(
                col()
                    .px(px(15. * scale))
                    .pt(px(13. * scale))
                    .gap(px(8. * scale))
                    .pb(px(60. * scale))
                    .child(
                        div()
                            .text_size(px(14.5 * scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(18.125 * scale))
                            .line_clamp(2)
                            .child(hit.title.clone()),
                    )
                    .child(facts),
            )
            .child(
                div()
                    .absolute()
                    .left(px(13. * scale))
                    .right(px(13. * scale))
                    .bottom(px(13. * scale))
                    .child(save),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some(hit) = s.finder.results.get(i) {
                    s.open_chapters(hit.title.clone(), saved_sources(hit, 8), true);
                    cx.notify()
                }
            }));
        motion.apply(card)
    }
    pub fn results_scroll(&self, w: f32, h: f32) -> bool {
        if self.boot != BootState::Ready || self.finder.order.is_empty() {
            return false;
        }
        let (columns, width) = grid_dimensions((w - 72.).min(1560.));
        let rows = self.finder.order.len().div_ceil(columns);
        rows as f32 * (width * 1.5 + 165. + 26.) + 28. + 117. + 28. + 140. - 26. > h
    }

    pub fn results_scrollbar(&self, viewport: Size<Pixels>) -> Div {
        page_scrollbar("result-scrollbar", &self.finder.list, viewport)
    }
    pub fn results_grid(&mut self, inner: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let previous_width = std::mem::replace(&mut self.finder.grid_width, inner);
        let f = &self.finder;
        let mut body = col()
            .w_full()
            .flex_1()
            .min_h_0()
            .pt(px(22.))
            .debug_selector(|| "results-viewport".into());
        let warn = || {
            row()
                .flex_wrap()
                .gap(px(10.))
                .rounded(px(13.))
                .mt(px(2.))
                .px(px(14.))
                .py(px(10.))
                .border_1()
                .border_color(rgba(0xe3b34166))
                .bg(rgba(0xe3b3411a))
        };
        if let Some(error) = &f.error {
            return body.child(warn().child(error.clone()).child(button(
                cx,
                "Try again",
                false,
                Self::search,
            )));
        }
        match f.availability {
            Availability::NoSources => return body.child(warn().child("No sources are installed yet.")
                .child(button_base(cx, "add-search-sources", false, |s, _| s.go(Sources))
                .debug_selector(||"add-search-sources".into()).gap(px(6.)).child(icon("plus",INK,15.)).child("Add sources"))),
            Availability::NoneSelected => return body.child(warn().debug_selector(|| "none-selected".into())
                .child("Every source is turned off for searching. Use the filter button and tick the ones you want.")),
            _ => {}
        }
        let searching = f.checking && (f.total == 0 || f.answered < f.total);
        if searching {
            body = body.child(
                col()
                    .items_center()
                    .gap(px(4.))
                    .py(px(24.))
                    .child(illustrations::loader(self.sprite_time(), 120.))
                    .child(format!(
                        "Searching… {} of {} sources answered",
                        f.answered, f.total
                    )),
            );
        } else if f.checking {
            body = body.child("Checking chapter lists to pick the best source for each…");
        } else if f.results.is_empty() {
            body = body.child(
                col()
                    .items_center()
                    .text_center()
                    .gap(px(4.))
                    .pt(px(44.))
                    .pb(px(36.))
                    .child(illustrations::magnifier(self.sprite_time(),self.settings.animations == library::Animations::Clean,220.))
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(16.))
                            .font_family(PIXEL)
                            .child("No results"),
                    )
                    .child(div().max_w(px(380.)).text_color(rgb(0x817f7f)).line_height(px(21.)).child(format!(
                        "It found nothing for “{}”. Try another spelling, or add more sources.",
                        f.submitted
                    ))),
            );
        }
        if !f.filters.is_empty() && !f.results.is_empty() && !searching {
            let pending = f.results.len().min(150).saturating_sub(f.tags.len());
            body = body.child(
                row()
                    .debug_selector(|| "filter-summary".into())
                    .flex_none()
                    .flex_wrap()
                    .mt(px(-4.))
                    .mb(px(4.))
                    .text_color(rgb(0x817f7f))
                    .text_size(px(12.47))
                    .line_height(px(18.))
                    .gap(px(12.))
                    .child(format!(
                        "Showing {} of {} results",
                        f.order.len(),
                        f.results.len()
                    ))
                    .when(f.filters.needs_tags() && f.checking && pending > 0, |r| {
                        r.child(illustrations::loader(self.sprite_time(), 36.))
                            .child(format!("Checking the genres of {pending} more…"))
                    })
                    .child(
                        button(cx, "Clear filters", false, |s, _| {
                            s.finder.filters = SearchFilters::default();
                            s.finder.reorder();
                        })
                        .debug_selector(|| "clear-filters".into())
                        .bg(transparent_black())
                        .text_color(rgb(0x817f7f))
                        .px(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.05)),
                    ),
            );
        }
        if !f.failures.is_empty() && !searching {
            body = body.child(
                row()
                    .flex_wrap()
                    .child(format!(
                        "These sources did not answer: {}.",
                        f.failures.join(", ")
                    ))
                    .child(
                        button_base(cx, "check-search-sources", false, |s, _| s.go(Sources))
                            .debug_selector(|| "check-search-sources".into())
                            .gap(px(6.))
                            .child(icon("refresh-cw", INK, 15.))
                            .child("Check sources"),
                    ),
            );
        }
        let (columns, width) = grid_dimensions(inner);
        let rows = f.order.len().div_ceil(columns);
        let previous = f.list.item_count();
        if rows == 0 {
            f.list.reset(0);
            return body;
        }
        // GPUI invalidates size hints on the first layout at each width.
        // Seed unmeasured rows after that pass, not on every scroll event.
        let estimate = px(width * 1.5 + 165. + 26. + 120. / rows as f32);
        if rows != previous {
            seed_rows(&f.list, rows, estimate);
        }
        if previous_width != inner || previous == 0 {
            let state = f.list.clone();
            let entity = cx.entity_id();
            window.defer(cx, move |_, cx| {
                if rows == state.item_count() {
                    seed_rows(&state, rows, estimate);
                    cx.notify(entity);
                }
            });
        }
        body.child(
            list(
                f.list.clone(),
                cx.processor(move |s, line: usize, window, cx| {
                    // Results stretch to the tallest title and facts in this row.
                    // Remember that measured height before a press so re-shaping
                    // one title never moves its neighbors or the next row.
                    let height =
                        window.with_global_id(("result-height", line).into(), |id, window| {
                            window.with_element_state(id, |last: Option<Rc<Cell<Pixels>>>, _| {
                                let value = last.unwrap_or_default();
                                (value.clone(), value)
                            })
                        });
                    let mut cards = row()
                        .items_stretch()
                        .gap(px(22.))
                        .pt(px(6.))
                        .pb(px(if line + 1 == rows { 140. } else { 20. }));
                    let mut resting = true;
                    for order in line * columns..((line + 1) * columns).min(s.finder.order.len()) {
                        let i = s.finder.order[order];
                        let motion = s.card(i, order, window, cx);
                        let transformed = motion.scale != 1. && height.get() > px(0.);
                        resting &= !transformed;
                        let card = s.result_card(i, width, height.get(), motion, cx);
                        cards = if transformed {
                            cards.child(div().flex_none().w(px(width)).h(height.get()).child(card))
                        } else {
                            cards.child(card)
                        };
                    }
                    if resting {
                        cards = cards.on_children_prepainted(move |children, _, _| {
                            if let Some(card) = children.first() {
                                height.set(card.size.height);
                            }
                        });
                    }
                    cards.into_any_element()
                }),
            )
            .flex_1()
            .w_full(),
        )
    }
}

fn grid_dimensions(inner: f32) -> (usize, f32) {
    let columns = (((inner + 22.) / 212.) as usize).max(1);
    (columns, (inner + 22.) / columns as f32 - 22.)
}

pub(super) fn seed_page(
    list: &ListState,
    count: usize,
    estimate: Pixels,
    window: &mut Window,
    cx: &mut Context<Point>,
) {
    seed_rows(list, count, estimate);
    let state = list.clone();
    let entity = cx.entity_id();
    // GPUI invalidates measured heights on the first layout at a new width.
    // Reapply the estimate to unmeasured rows, retaining the visible anchor.
    window.defer(cx, move |_, cx| {
        if count == state.item_count() {
            seed_rows(&state, count, estimate);
            cx.notify(entity);
        }
    });
}

pub(super) fn seed_rows(list: &ListState, rows: usize, estimate: Pixels) {
    let anchor = list.logical_scroll_top();
    list.reset_with_uniform_height(rows, estimate);
    list.scroll_to(anchor);
}
