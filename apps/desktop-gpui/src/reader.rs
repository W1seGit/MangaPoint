//! Continuous chapter reader. Coordinates in edges are multiples of the
//! column width, so zooming and resizing never remeasure or decode the book.
use super::*;
use illustrations::icon;
use read_rules::{
    Action, ZoomChoice, apply_zoom_choice, chapter_step, key_action, percent_finished,
    resolve_look, zoom_choice, zoom_from_pinch, zoom_step, zoom_wheel,
};
use reading_progress::{chapter_label, start_place};
use scene::*;
use std::{ops::Range, time::Duration};

const CURVE: [f32; 4] = [0.25, 0.1, 0.25, 1.];
const WAIT: Duration = Duration::from_millis(2800);

struct Transition {
    from: f32,
    to: f32,
    since: Instant,
    seconds: f32,
}
impl Transition {
    fn new(from: f32, to: f32, seconds: f32) -> Self {
        Self {
            from,
            to,
            since: Instant::now(),
            seconds,
        }
    }
    fn sample(&self) -> f32 {
        self.from
            + (self.to - self.from) * ease(self.since.elapsed().as_secs_f32() / self.seconds, CURVE)
    }
}
#[derive(Default)]
struct Layout {
    edges: Vec<f32>,
    width: f32,
    height: f32,
    column: f32,
    tail: f32,
    y: f32,
    pan: f32,
    resume: f32,
}
impl Layout {
    fn total(&self) -> f32 {
        self.column * self.edges.last().copied().unwrap_or_default()
    }
    fn limit(&self) -> f32 {
        (self.total() + self.tail - self.height).max(0.)
    }
    fn fraction(&self) -> f32 {
        ((self.y + self.height * 0.35) / self.total().max(1.)).clamp(0., 1.)
    }
    fn page(&self, y: f32) -> usize {
        self.edges
            .partition_point(|e| *e * self.column <= y)
            .saturating_sub(1)
            .min(self.edges.len().saturating_sub(2))
    }
    fn visible(&self) -> Range<usize> {
        self.page(self.y).saturating_sub(1)
            ..(self.page(self.y + self.height) + 2).min(self.edges.len().saturating_sub(1))
    }
    fn fit(&mut self, w: f32, h: f32, zoom: u16, tail: f32) {
        let column = w.min((w * 0.36).clamp(640., 860.)) * zoom as f32 / 100.;
        if self.column == column && self.width == w && self.height == h && self.tail == tail {
            return;
        }
        let anchor = if self.column > 0. {
            self.fraction()
        } else {
            self.resume
        };
        let ratio = column / self.column.max(1.);
        self.column = column;
        self.width = w;
        self.height = h;
        self.tail = tail;
        self.y = (anchor * self.total() - h * 0.35).clamp(0., self.limit());
        self.pan_by(self.pan * (ratio - 1.));
    }
    fn pan_by(&mut self, delta: f32) {
        let over = ((self.column - self.width) * 0.5).max(0.);
        self.pan = (self.pan + delta).clamp(-over, over)
    }
}
pub struct Strip {
    pub back: Page,
    pub owns_fullscreen: bool,
    layout: Layout,
    zoom: u16,
    pinch: f32,
    scrolling: Option<Transition>,
    fading: Option<Transition>,
    hide_timer: Option<Task<()>>,
    last_move: Instant,
    over_controls: bool,
    save_timer: Option<Task<()>>,
    saved: Option<(usize, f32, u16)>,
    cached: Vec<PathBuf>,
    zoom_box: Entity<InputState>,
    zoom_menu: bool,
    menu: UniformListScrollHandle,
}
impl Strip {
    pub fn new(window: &mut Window, cx: &mut Context<Point>) -> Self {
        let zoom_box = cx.new(|cx| InputState::new(window, cx).default_value("Fit page"));
        cx.subscribe_in(&zoom_box, window, |s, field, e: &InputEvent, window, cx| {
            if !s.ui.reader_options {
                return;
            }
            match e {
                InputEvent::Focus => s.strip.zoom_menu = true,
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    if let Some(choice) = ZoomChoice::parse(&field.read(cx).value()) {
                        s.change_zoom(apply_zoom_choice(choice));
                    }
                    s.update_zoom_box(window, cx);
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        s.strip.zoom_menu = false;
                        window.focus(&s.page_focus, cx);
                    }
                }
                InputEvent::Change => return,
            }
            cx.notify()
        })
        .detach();
        Self {
            back: Library,
            owns_fullscreen: false,
            layout: Layout::default(),
            zoom: 100,
            pinch: 100.,
            scrolling: None,
            fading: None,
            hide_timer: None,
            last_move: Instant::now(),
            over_controls: false,
            save_timer: None,
            saved: None,
            cached: vec![],
            zoom_box,
            zoom_menu: false,
            menu: UniformListScrollHandle::new(),
        }
    }
    pub fn close(&mut self) {
        self.scrolling = None;
        self.hide_timer = None;
        self.save_timer = None;
        self.fading = None;
        self.zoom_menu = false;
        self.over_controls = false;
        self.saved = None;
        self.layout = Layout::default();
    }
    pub fn release(&mut self, cx: &mut App) {
        for path in self.cached.drain(..) {
            ImageSource::from(path).remove_asset(cx);
        }
    }
    fn retain(&mut self, paths: &[PathBuf], cx: &mut App) {
        if self.cached == paths {
            return;
        }
        for path in self.cached.drain(..) {
            if !paths.contains(&path) {
                ImageSource::from(path).remove_asset(cx);
            }
        }
        self.cached.extend_from_slice(paths);
    }
}

impl Point {
    pub fn open_strip(&mut self, id: String, key: String, pages: Vec<PathBuf>, edges: Vec<f32>) {
        self.flush_reader();
        self.strip.close();
        self.book = id;
        self.chapter = key;
        self.pages = pages;
        let progress = self.db.reading_of(&self.book);
        self.strip.zoom = resolve_look(progress.and_then(|p| p.prefs.zoom)).zoom;
        let start = start_place(
            &[(&self.chapter, self.pages.len())],
            progress,
            Some(&self.chapter),
        )
        .unwrap();
        self.index = if self.page == Reader { 0 } else { start.page };
        self.strip.layout.resume = if self.page == Reader {
            0.
        } else if start.scroll > 0. {
            start.scroll
        } else {
            edges[self.index] / edges.last().unwrap()
        };
        self.strip.layout.edges = edges;
        self.strip.last_move = Instant::now();
        self.go(Reader);
    }
    pub fn flush_reader(&mut self) {
        let layout = &self.strip.layout;
        if self.page != Reader || self.pages.is_empty() || layout.column == 0. {
            return;
        }
        let scroll = layout.fraction();
        self.index = layout.page(layout.y + layout.height - 8.);
        let state = (self.index, scroll, self.strip.zoom);
        if self.strip.saved == Some(state) {
            return;
        }
        self.strip.saved = Some(state);
        let prefs = self.db.with_reading(&self.book, |p| {
            p.prefs.zoom = Some(self.strip.zoom);
            p.record(
                &self.chapter,
                self.index,
                scroll,
                self.pages.len(),
                service::now(),
            );
            p.prefs
        });
        if let Some(prefs) = prefs {
            let _ = self.tx.try_send((
                Command::Bookmark(
                    self.book.clone(),
                    self.chapter.clone(),
                    self.index,
                    scroll,
                    self.pages.len(),
                    prefs,
                ),
                CancelFlag::new(),
            ));
        }
    }
    fn tick_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = &mut self.strip.layout;
        if let Some(scroll) = &self.strip.scrolling {
            layout.y = scroll.sample().clamp(0., layout.limit());
            if layout.y == scroll.to || scroll.since.elapsed().as_secs_f32() >= scroll.seconds {
                self.strip.scrolling = None
            } else {
                window.request_animation_frame()
            }
        }
        self.index = layout.page(layout.y + layout.height - 8.);
        if self.strip.saved.is_none() {
            self.flush_reader()
        } else if self.strip.saved != Some((self.index, layout.fraction(), self.strip.zoom))
            && self.strip.save_timer.is_none()
        {
            // Throttle writes while scrolling. Leaving the strip flushes synchronously to the worker.
            self.strip.save_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let _ = this.update(cx, |s, _| {
                    s.strip.save_timer = None;
                    s.flush_reader()
                });
            }));
        }
        if self.settings.reader_bars_always
            || self.ui.hidden
            || self.ui.reader_options
            || self.ui.reader_chapters
        {
            self.strip.hide_timer = None;
        } else if self.strip.hide_timer.is_none() {
            self.strip.last_move = Instant::now();
            self.strip.hide_timer = Some(cx.spawn(async move |this, cx| {
                let mut delay = WAIT;
                loop {
                    cx.background_executor().timer(delay).await;
                    let Ok(Some(next)) = this.update(cx, |s, cx| {
                        if s.strip.over_controls {
                            return Some(Duration::from_millis(1500));
                        }
                        let remaining = WAIT.saturating_sub(s.strip.last_move.elapsed());
                        if !remaining.is_zero() {
                            return Some(remaining);
                        }
                        s.show_controls(false, cx);
                        None
                    }) else {
                        break;
                    };
                    delay = next;
                }
            }));
        }
    }
    fn show_controls(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.strip.last_move = Instant::now();
        if self.settings.reader_bars_always || self.ui.hidden != shown {
            return;
        }
        self.ui.hidden = !shown;
        let from = self
            .strip
            .fading
            .as_ref()
            .map_or(f32::from(!shown), Transition::sample);
        self.strip.fading = (self.settings.animations == library::Animations::Clean)
            .then(|| Transition::new(from, f32::from(shown), 0.22));
        cx.notify()
    }
    fn scroll_reader(&mut self, delta: f32, smooth: bool) {
        let layout = &mut self.strip.layout;
        let start = if smooth {
            self.strip.scrolling.as_ref().map_or(layout.y, |m| m.to)
        } else {
            layout.y
        };
        let to = (start + delta).clamp(0., layout.limit());
        if smooth && self.settings.animations == library::Animations::Clean {
            self.strip.scrolling = Some(Transition::new(layout.y, to, 0.24))
        } else {
            self.strip.scrolling = None;
            layout.y = to;
        }
    }
    fn select_chapter(&mut self, index: usize) {
        self.ui.reader_chapters = false;
        if let Some(c) = self.db.find(&self.book).and_then(|b| b.chapters.get(index)) {
            let key = c.key.clone();
            self.flush_reader();
            self.send(Command::Read(self.book.clone(), key), "Opening…");
        }
    }
    fn adjacent(&self, next: bool) -> Option<usize> {
        let chapters = &self.db.find(&self.book)?.chapters;
        chapter_step(
            chapters.len(),
            chapters.iter().position(|c| c.key == self.chapter)?,
            next,
        )
    }
    fn step_chapter(&mut self, next: bool) {
        if let Some(index) = self.adjacent(next) {
            self.select_chapter(index)
        }
    }
    fn change_zoom(&mut self, zoom: u16) {
        self.strip.scrolling = None;
        self.strip.zoom = zoom;
    }
    fn update_zoom_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = zoom_choice(self.strip.zoom).label();
        self.strip
            .zoom_box
            .update(cx, |i, cx| i.set_value(text, window, cx))
    }
    fn close_reading_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.reader_options = false;
        self.strip.zoom_menu = false;
        window.focus(&self.page_focus, cx);
        cx.notify()
    }
    pub fn reader_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mods = e.keystroke.modifiers;
        if mods.alt || mods.platform {
            return;
        }
        let key = match e.keystroke.key.as_str() {
            "escape" => "Escape",
            "up" => "ArrowUp",
            "down" => "ArrowDown",
            "pageup" => "PageUp",
            "pagedown" => "PageDown",
            "home" => "Home",
            "end" => "End",
            "space" => " ",
            "f11" => "F11",
            k => k,
        };
        let Some(action) = key_action(key, mods.shift, mods.control)
            .or_else(|| (key == "h" && !mods.control).then_some(Action::ToggleBar))
        else {
            return;
        };
        if self.ui.reader_options || self.ui.reader_chapters {
            if action != Action::Back {
                return;
            }
            if self.strip.zoom_menu {
                self.strip.zoom_menu = false;
                window.focus(&self.page_focus, cx)
            } else if self.ui.reader_options {
                self.close_reading_settings(window, cx)
            } else {
                self.ui.reader_chapters = false
            }
        } else {
            if action != Action::ToggleBar {
                self.show_controls(true, cx);
            }
            match action {
                Action::ScrollPages(n) => {
                    self.scroll_reader(n as f32 * self.strip.layout.height * 0.9, true)
                }
                Action::ScrollLines(n) => self.scroll_reader(n as f32 * 60., true),
                Action::First => self.scroll_reader(-f32::INFINITY, true),
                Action::Last => self.scroll_reader(f32::INFINITY, true),
                Action::PrevChapter | Action::NextChapter => {
                    self.step_chapter(action == Action::NextChapter)
                }
                Action::ZoomIn | Action::ZoomOut => {
                    self.change_zoom(zoom_step(self.strip.zoom, action == Action::ZoomIn))
                }
                Action::ZoomReset => self.change_zoom(100),
                Action::Fullscreen => {
                    self.strip.owns_fullscreen = !window.is_fullscreen();
                    window.toggle_fullscreen()
                }
                Action::Back if self.strip.owns_fullscreen && window.is_fullscreen() => {
                    self.strip.owns_fullscreen = false;
                    window.toggle_fullscreen();
                }
                Action::Back => self.go(self.strip.back),
                Action::ToggleBar => self.show_controls(self.ui.hidden, cx),
            }
        }
        cx.stop_propagation();
        cx.notify()
    }
}

fn control(
    id: &'static str,
    name: &'static str,
    arrow: bool,
    pinned: bool,
    cx: &Context<Point>,
    click: impl Fn(&mut Point, &mut Window, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .occlude()
        .debug_selector(move || id.into())
        .flex_none()
        .justify_center()
        .rounded_full()
        .size(px(if arrow { 48. } else { 46. }))
        .cursor_pointer()
        .bg(rgba(if !arrow {
            0xffffff24
        } else if pinned {
            0x00000047
        } else {
            0
        }))
        .hover(move |r| r.bg(rgba(if arrow { 0xffffff1a } else { 0xffffff3d })))
        .child(icon(name, INK, if arrow { 26. } else { 20. }))
        .on_hover(cx.listener(|s, over, _, _| s.strip.over_controls = *over))
        .on_click(cx.listener(move |s, _, window, cx| {
            click(s, window, cx);
            cx.notify()
        }))
}

impl Point {
    fn reading_settings(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let pinned = self.settings.reader_bars_always;
        let line = |name: &'static str| {
            row()
                .w_full()
                .py_4()
                .justify_between()
                .border_b_1()
                .border_color(rgb(THIRD))
                .when(w <= 700., |el| el.flex_col().items_start())
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
        };
        let field_width = if w <= 700. { w - 40. } else { 300. };
        let field = row()
            .w(px(field_width))
            .gap_2()
            .rounded_xl()
            .bg(rgb(DARK))
            .h(px(42.))
            .px_3()
            .child(icon("zoom-in", INK, 15.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "reader-zoom-box".into())
                    .child(
                        Input::new(&self.strip.zoom_box)
                            .appearance(false)
                            .text_color(rgb(INK))
                            .px_0(),
                    ),
            )
            .child(
                row()
                    .id("reader-zoom-toggle")
                    .debug_selector(|| "reader-zoom-toggle".into())
                    .h_full()
                    .cursor_pointer()
                    .child(icon("chevron-down", INK, 15.))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.strip.zoom_menu ^= true;
                        cx.notify()
                    })),
            );
        let mut segment = row()
            .gap_0()
            .bg(rgb(DARK))
            .rounded_full()
            .p_1()
            .w(px(field_width));
        for (v, name, id) in [
            (false, "Hide while reading", "reader-bars-auto"),
            (true, "Always show", "reader-bars-always"),
        ] {
            segment = segment.child(
                button(cx, name, v == pinned, move |s, _| {
                    s.settings.reader_bars_always = v;
                    s.ui.hidden = false;
                    s.strip.fading = None;
                    s.save()
                })
                .px_2()
                .flex_1()
                .text_size(px(13.))
                .whitespace_nowrap()
                .debug_selector(move || id.into())
                .when(v != pinned, |el| el.bg(rgb(DARK))),
            );
        }
        let mut body = col()
            .relative()
            .w_full()
            .max_w(px(680.))
            .px(px(20.))
            .gap_0()
            .child(
                row()
                    .gap(px(14.))
                    .pt_4()
                    .pb(px(18.))
                    .child(control(
                        "reader-settings-close",
                        "arrow-left",
                        false,
                        false,
                        cx,
                        Self::close_reading_settings,
                    ))
                    .child(
                        div()
                            .text_size(px(21.))
                            .text_color(white())
                            .font_weight(FontWeight::BOLD)
                            .child("Reading settings"),
                    ),
            )
            .child(line("Zoom").child(field))
            .child(line("Controls").child(segment));
        if self.strip.zoom_menu {
            let mut menu = col()
                .id("zoom-list")
                .overflow_y_scroll()
                .absolute()
                .top(px(if w <= 700. { 178. } else { 140. }))
                .right(px(20.))
                .w(px(field_width))
                .max_h(px(h * 0.5))
                .p_1()
                .bg(rgb(DARK))
                .rounded_xl()
                .border_1()
                .border_color(rgb(SUB))
                .shadow_lg()
                .gap_0()
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.strip.zoom_menu = false;
                    cx.notify()
                }));
            for z in [100, 25, 50, 75, 90, 125, 150, 200, 300, 400, 500] {
                menu = menu.child(
                    row()
                        .id(("reader-zoom", z as usize))
                        .debug_selector(move || format!("reader-zoom-{z}"))
                        .h(px(36.))
                        .flex_none()
                        .px_3()
                        .cursor_pointer()
                        .rounded_lg()
                        .when(z == self.strip.zoom, |el| el.bg(rgb(THIRD)))
                        .hover(|el| el.bg(rgb(SUB)))
                        .child(zoom_choice(z).label())
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.change_zoom(z);
                            s.update_zoom_box(window, cx);
                            s.strip.zoom_menu = false;
                            window.focus(&s.page_focus, cx);
                            cx.notify()
                        })),
                )
            }
            body = body.child(menu)
        }
        col().size_full().bg(rgb(BG)).items_center().child(body)
    }
    fn chapter_menu(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let count = self.db.find(&self.book).map_or(0, |b| b.chapters.len());
        let width = 260_f32.min(w - 12.);
        let list = uniform_list(
            "reader-chapters",
            count,
            cx.processor(|s, range: Range<usize>, _, cx| {
                let Some(b) = s.db.find(&s.book) else {
                    return vec![];
                };
                let progress = s.db.reading_of(&s.book);
                range
                    .map(|i| {
                        let chapter = &b.chapters[i];
                        row()
                            .id(("reader-chapter", i))
                            .debug_selector(move || format!("reader-chapter-{i}"))
                            .h(px(38.))
                            .px_3()
                            .justify_between()
                            .rounded_lg()
                            .cursor_pointer()
                            .when(s.chapter == chapter.key, |r| r.bg(rgb(THIRD)))
                            .hover(|r| r.bg(rgb(SUB)))
                            .child(div().truncate().child(chapter_label(chapter)))
                            .when(progress.is_some_and(|p| p.is_read(&chapter.key)), |r| {
                                r.child(icon("check", INK, 14.))
                            })
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.select_chapter(i);
                                cx.notify()
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.strip.menu)
        .h(px((count as f32 * 38.).min(h * 0.6)))
        .w_full();
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("dismiss-chapters")
                    .occlude()
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.ui.reader_chapters = false;
                        cx.notify()
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left(px((w - width) / 2.))
                    .w(px(width))
                    .top(px(54.))
                    .occlude()
                    .p_1()
                    .bg(rgb(DARK))
                    .border_1()
                    .border_color(rgb(SUB))
                    .rounded_xl()
                    .shadow_lg()
                    .child(list),
            )
    }
    fn end_card(&self, label: &str, cx: &Context<Self>) -> Div {
        let chapter = |next| {
            self.adjacent(next)
                .and_then(|i| self.db.find(&self.book)?.chapters.get(i))
                .map(chapter_label)
        };
        let next = chapter(true);
        let buttons = row()
            .justify_center()
            .flex_wrap()
            .gap(px(10.))
            .mt_3()
            .when_some(chapter(false), |r, prev| {
                r.child(
                    button_base(cx, "reader-prev-chapter", false, |s, _| {
                        s.step_chapter(false)
                    })
                    .gap_2()
                    .child(icon("arrow-left", INK, 16.))
                    .child(format!("Previous · {prev}")),
                )
            })
            .map(|r| {
                if let Some(n) = &next {
                    r.child(
                        button_base(cx, "reader-next-chapter", true, |s, _| s.step_chapter(true))
                            .gap_2()
                            .child(format!("Next · {n}"))
                            .child(icon("arrow-right", DARK, 16.)),
                    )
                } else {
                    r.child(
                        button_base(cx, "reader-end-back", false, |s, _| s.go(s.strip.back))
                            .debug_selector(|| "reader-end-back".into())
                            .gap_2()
                            .child(icon("arrow-left", INK, 16.))
                            .child("Back to your library"),
                    )
                }
            });
        col()
            .absolute()
            .left_0()
            .right_0()
            .top(px(self.strip.layout.total() - self.strip.layout.y))
            .occlude()
            .gap_1()
            .pt(px(56.))
            .items_center()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(white())
                    .child(format!("End of {label}")),
            )
            .when(next.is_none(), |el| {
                el.child(
                    div()
                        .text_color(rgb(0x817f7f))
                        .child("That was the last downloaded chapter."),
                )
            })
            .child(buttons)
    }
    fn bars(&self, alpha: f32, label: String, title: String, cx: &Context<Self>) -> [Div; 2] {
        let pinned = self.settings.reader_bars_always;
        let bar = |top: bool| {
            let height = if top { 60. } else { 76. };
            let shift = px((alpha - 1.) * height);
            row()
                .absolute()
                .left_0()
                .right_0()
                .opacity(alpha)
                .h(px(height))
                .map(|el| if top { el.top(shift) } else { el.bottom(shift) })
                .when(!pinned, |el| {
                    el.bg(linear_gradient(
                        if top { 180. } else { 0. },
                        linear_color_stop(rgba(0x00000066), 0.),
                        linear_color_stop(rgba(0), 1.),
                    ))
                })
        };
        let picker = row()
            .id("reader-chapter-picker")
            .occlude()
            .debug_selector(|| "reader-chapter-picker".into())
            .px_3()
            .py(px(10.))
            .gap(px(6.))
            .min_w_0()
            .cursor_pointer()
            .rounded_full()
            .when(pinned, |r| r.bg(rgba(0x00000047)))
            .child(
                div()
                    .truncate()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
            .child(icon("chevron-down", INK, 14.))
            .on_hover(cx.listener(|s, over, _, _| s.strip.over_controls = *over))
            .on_click(cx.listener(|s, _, _, cx| {
                s.ui.reader_chapters ^= true;
                if let Some(i) =
                    s.db.find(&s.book)
                        .and_then(|b| b.chapters.iter().position(|c| c.key == s.chapter))
                {
                    s.strip.menu.scroll_to_item(i, ScrollStrategy::Center);
                }
                cx.notify()
            }));
        let header = bar(true)
            .gap_1()
            .px(px(6.))
            .child(control(
                "reader-back",
                "book-open",
                false,
                pinned,
                cx,
                |s, _, _| s.go(s.strip.back),
            ))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .gap_0()
                    .child(control(
                        "reader-arrow-left",
                        "chevron-left",
                        true,
                        pinned,
                        cx,
                        |s, _, _| s.step_chapter(false),
                    ))
                    .child(picker)
                    .child(control(
                        "reader-arrow-right",
                        "chevron-right",
                        true,
                        pinned,
                        cx,
                        |s, _, _| s.step_chapter(true),
                    )),
            )
            .child(control(
                "reader-view-button",
                "settings",
                false,
                pinned,
                cx,
                |s, window, cx| {
                    s.ui.reader_options = true;
                    s.strip.over_controls = false;
                    s.update_zoom_box(window, cx);
                },
            ));
        let footer = bar(false)
            .justify_center()
            .items_end()
            .px(px(14.))
            .pb_3()
            .child(
                col()
                    .gap(px(2.))
                    .min_w_0()
                    .items_center()
                    .text_center()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(0x817f7f))
                            .child(format!(
                                "{}%",
                                percent_finished(self.strip.layout.fraction())
                            )),
                    ),
            );
        [header, footer]
    }
    pub fn reader(&mut self, w: f32, h: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let last = self.adjacent(true).is_none();
        let tail = if last { 274. } else { 248. } + if w < 400. { 44. } else { 0. };
        self.strip.layout.fit(w, h, self.strip.zoom, tail);
        self.tick_reader(window, cx);
        if self.ui.reader_options {
            return self.reading_settings(w, h, cx);
        }
        let visible = self.strip.layout.visible();
        self.strip.retain(&self.pages[visible.clone()], cx);
        let book = self.db.find(&self.book);
        let label = book
            .and_then(|b| b.chapter(&self.chapter))
            .map(chapter_label)
            .unwrap_or_default();
        let title = book.map(|b| b.title.clone()).unwrap_or_default();
        let l = &self.strip.layout;
        let mut stage = div()
            .id("reader-stage")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(60.));
                let y = f32::from(delta.y);
                if e.modifiers.control {
                    s.change_zoom(zoom_wheel(s.strip.zoom, -y as f64));
                } else {
                    s.strip.layout.pan_by(if e.modifiers.shift {
                        y
                    } else {
                        f32::from(delta.x)
                    });
                    if !e.modifiers.shift {
                        s.scroll_reader(-y, matches!(e.delta, ScrollDelta::Lines(_)))
                    }
                }
                cx.notify()
            }))
            .on_pinch(cx.listener(|s, e: &PinchEvent, _, cx| {
                if e.phase == TouchPhase::Started {
                    s.strip.pinch = s.strip.zoom as f32
                }
                s.strip.pinch = (s.strip.pinch * (1. + e.delta)).clamp(25., 500.);
                s.change_zoom(zoom_from_pinch(s.strip.pinch as f64));
                cx.notify()
            }))
            .on_click(cx.listener(|s, _, _, cx| s.show_controls(s.ui.hidden, cx)));
        for i in visible {
            let top = (l.edges[i] * l.column - l.y).round();
            let bottom = (l.edges[i + 1] * l.column - l.y).round();
            let path = self.pages[i].clone();
            let entity = cx.weak_entity();
            stage = stage.child(
                img(path.clone())
                    .absolute()
                    .top(px(top))
                    .left(px(((w - l.column) / 2. + l.pan).round()))
                    .w(px(l.column))
                    .h(px(bottom - top))
                    .bg(rgb(0x0c0c0c))
                    .with_fallback(move || {
                        let entity = entity.clone();
                        let path = path.clone();
                        col()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .bg(rgb(DARK))
                            .child("This page could not be opened.")
                            .child(
                                div()
                                    .id(("retry-page", i))
                                    .cursor_pointer()
                                    .child("Try again")
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        ImageSource::from(path.clone()).remove_asset(cx);
                                        let _ = entity.update(cx, |_, cx| cx.notify());
                                    }),
                            )
                            .into_any_element()
                    }),
            );
        }
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(black())
            .on_mouse_move(cx.listener(|s, _, _, cx| s.show_controls(true, cx)))
            .child(stage);
        if l.total() - l.y < h {
            root = root.child(self.end_card(&label, cx))
        }
        let alpha = self
            .strip
            .fading
            .as_ref()
            .map_or(f32::from(!self.ui.hidden), Transition::sample);
        if self.strip.fading.is_some() {
            if alpha == f32::from(!self.ui.hidden) {
                self.strip.fading = None
            } else {
                window.request_animation_frame()
            }
        }
        if alpha > 0. {
            root = root.children(self.bars(alpha, label, title, cx))
        }
        if self.ui.reader_chapters {
            root = root.child(self.chapter_menu(w, h, cx))
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;

    #[test]
    fn long_strip_keeps_only_nearby_pages_and_restores_the_same_line() {
        let mut layout = Layout {
            edges: (0..=10000).map(|i| i as f32 * 1.5).collect(),
            resume: 0.5,
            ..Default::default()
        };
        layout.fit(1440., 900., 100, 250.);
        assert_eq!(layout.column, 640.);
        assert_eq!(layout.page(layout.y + layout.height - 8.), 5000);
        assert_eq!(layout.visible(), 4998..5002);
        layout.fit(1024., 700., 250, 250.);
        assert_eq!(layout.column, 1600.);
        assert!((layout.fraction() - 0.5).abs() < 0.00001);
        layout.pan_by(10000.);
        assert_eq!(layout.pan, 288.);
        layout.fit(560., 780., 100, 250.);
        assert_eq!(layout.column, 560.);
        assert_eq!(layout.pan, 0.);
        assert!((layout.fraction() - 0.5).abs() < 0.00001);
    }

    #[test]
    fn mixed_page_shapes_stay_contiguous_at_fractional_zoom() {
        let mut l = Layout {
            edges: vec![0., 0.5, 2., 4.],
            ..Default::default()
        };
        l.fit(2400., 900., 125, 250.);
        assert_eq!(l.column, 1075.);
        assert_eq!(l.page(537.), 0);
        assert_eq!(l.page(537.5), 1);
        assert_eq!(l.page(2150.), 2);
        assert_eq!(l.page(6000.), 2);
        assert_eq!(l.limit(), 3650.);
    }
}
