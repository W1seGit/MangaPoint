//! Continuous chapter reader. Coordinates in edges are multiples of the
//! column width, so zooming and resizing never remeasure or decode the book.
use super::*;
use gpui_component::scroll::{Scrollbar, ScrollbarHandle};
use illustrations::icon;
use read_rules::{
    Action, ZoomChoice, apply_zoom_choice, chapter_step, key_action, percent_finished,
    resolve_look, zoom_choice, zoom_from_pinch, zoom_step, zoom_wheel,
};
use reading_progress::{chapter_label, start_place};
use scene::*;
use std::{cell::Cell, ops::Range, rc::Rc, time::Duration};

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
        // WebKit sizes the column in viewport units, then clamps it to
        // the available stage. Reserve a track only on an overflowing axis.
        let base = (w * 0.36).clamp(640., 860.);
        let column_at = |width: f32| width.min(base) * zoom as f32 / 100.;
        let total = column_at(w) * self.edges.last().copied().unwrap_or(0.) + tail;
        let w = if total > h - if column_at(w) > w { 12. } else { 0. } {
            w - 12.
        } else {
            w
        };
        let column = column_at(w);
        let h = if column > w { h - 12. } else { h };
        if self.column == column && self.width == w && self.height == h && self.tail == tail {
            return;
        }
        let anchor = if self.column > 0. {
            self.fraction()
        } else {
            self.resume
        };
        let scroll_left = (self.column - self.width).max(0.) * 0.5 - self.pan;
        self.column = column;
        self.width = w;
        self.height = h;
        self.tail = tail;
        self.y = (anchor * self.total() - h * 0.35).clamp(0., self.limit());
        self.pan = (column - w).max(0.) * 0.5 - scroll_left;
        self.pan_by(0.);
    }
    fn pan_by(&mut self, delta: f32) {
        let over = ((self.column - self.width) * 0.5).max(0.);
        self.pan = (self.pan + delta).clamp(-over, over)
    }
}
/// The strip paints only nearby pages. Present its full extent to GPUI's
/// scrollbar and consume a drag at the next frame without laying out a huge list.
#[derive(Clone)]
struct StripScroll {
    viewport: Size<Pixels>,
    content: Size<Pixels>,
    offset: gpui::Point<Pixels>,
    pending: Rc<Cell<Option<gpui::Point<Pixels>>>>,
}
impl ScrollbarHandle for StripScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        Bounds::new(gpui::point(px(0.), px(0.)), self.viewport)
    }
    fn content_size(&self) -> Size<Pixels> {
        self.content
    }
    fn offset(&self) -> gpui::Point<Pixels> {
        self.offset
    }
    fn set_offset(&self, offset: gpui::Point<Pixels>) {
        self.pending.set(Some(offset));
    }
}

pub struct Strip {
    pub back: Page,
    pub owns_fullscreen: bool,
    layout: Layout,
    request: Option<CancelFlag>,
    resume: bool,
    quality: Option<Task<()>>,
    improve: Vec<String>,
    zoom: u16,
    pinch: f32,
    scrolling: Option<Transition>,
    seek: Rc<Cell<Option<gpui::Point<Pixels>>>>,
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
            request: None,
            resume: false,
            quality: None,
            improve: vec![],
            zoom: 100,
            pinch: 100.,
            scrolling: None,
            seek: Default::default(),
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
        self.quality = None;
        self.improve.clear();
        self.close_chapter();
    }
    fn close_chapter(&mut self) {
        if let Some(request) = self.request.take() {
            request.cancel();
        }
        self.scrolling = None;
        self.seek = Default::default();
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
    pub fn begin_reading(&mut self, id: String, key: String) {
        self.flush_reader();
        self.prepare_reader(id, key);
        self.request_pages();
    }

    pub(super) fn prepare_reader(&mut self, id: String, key: String) {
        let continuing = self.page == Reader && self.book == id;
        if continuing {
            self.strip.close_chapter();
        } else {
            self.strip.close();
        }
        self.strip.resume = !continuing;
        self.book = id;
        self.chapter = key;
        self.pages.clear();
        self.index = 0;
        let progress = self.db.reading_of(&self.book);
        self.strip.zoom = resolve_look(progress.and_then(|p| p.prefs.zoom)).zoom;
        self.strip.last_move = Instant::now();
        self.go(Reader);
    }
    fn request_pages(&mut self) {
        let request = CancelFlag::new();
        if let Some(older) = self.strip.request.replace(request.clone()) {
            older.cancel();
        }
        if self
            .tx
            .try_send((
                Command::Read(self.book.clone(), self.chapter.clone()),
                request,
            ))
            .is_err()
        {
            self.strip.request = None;
        }
    }
    pub fn receive_pages(
        &mut self,
        request: CancelFlag,
        pages: Vec<PathBuf>,
        edges: Vec<f32>,
        cx: &mut App,
    ) {
        if self.page != Reader
            || !self
                .strip
                .request
                .as_ref()
                .is_some_and(|r| r.same(&request))
        {
            return;
        }
        self.strip.request = None;
        self.strip.release(cx);
        self.show_pages(pages, edges);
    }
    pub(super) fn show_pages(&mut self, pages: Vec<PathBuf>, edges: Vec<f32>) {
        let replacing = !self.pages.is_empty();
        let previous = self.strip.layout.fraction();
        self.strip.layout = Layout::default();
        self.pages = pages;
        self.strip.saved = None;
        self.strip.scrolling = None;
        if self.pages.is_empty() {
            return;
        }
        if replacing {
            self.strip.layout.resume = previous;
        } else if self.strip.resume
            && let Some(start) = start_place(
                &[(&self.chapter, self.pages.len())],
                self.db.reading_of(&self.book),
                Some(&self.chapter),
            )
        {
            self.index = start.page;
            self.strip.layout.resume = if start.scroll > 0. {
                start.scroll
            } else {
                edges[self.index] / edges.last().unwrap()
            };
        }
        self.strip.layout.edges = edges;
    }

    /// Files may be swapped in place while the reader is open. Keep the old
    /// frame until the new dimensions arrive and then invalidate its assets.
    pub fn reader_library_changed(&mut self, old: &LibraryDb, cx: &mut App) {
        let before = old.find(&self.book);
        let after = self.db.find(&self.book);
        let Some(book) = after.filter(|b| !b.chapters.is_empty()) else {
            self.strip.close();
            self.strip.release(cx);
            self.pages.clear();
            return;
        };
        let Some(chapter) = book.chapter(&self.chapter) else {
            let index = before
                .and_then(|b| b.chapters.iter().position(|c| c.key == self.chapter))
                .unwrap_or(0)
                .min(book.chapters.len() - 1);
            let key = book.chapters[index].key.clone();
            self.prepare_reader(self.book.clone(), key);
            self.request_pages();
            return;
        };
        if before
            .and_then(|b| b.chapter(&self.chapter))
            .is_none_or(|c| {
                (c.downloaded_at, c.bytes, c.pages, c.quality)
                    != (
                        chapter.downloaded_at,
                        chapter.bytes,
                        chapter.pages,
                        chapter.quality,
                    )
            })
        {
            self.request_pages();
        }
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
        if let Some(offset) = self.strip.seek.take() {
            self.strip.scrolling = None;
            layout.y = (-f32::from(offset.y)).clamp(0., layout.limit());
            layout.pan = (layout.column - layout.width).max(0.) * 0.5 + f32::from(offset.x);
            layout.pan_by(0.);
        }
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
        let field_width = if w <= 700. { 440. } else { 300. };
        let field = row()
            .w(px(field_width))
            .gap_0()
            .rounded(px(8.))
            .bg(rgb(SUB))
            .border_1()
            .border_color(rgb(if self.strip.zoom_menu { INK } else { 0x5a4739 }))
            .h(px(31.))
            .pl(px(11.))
            .child(icon("zoom-in", 0x817f7f, 15.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(12.))
                    .pr(px(8.))
                    .debug_selector(|| "reader-zoom-box".into())
                    .child(
                        Input::new(&self.strip.zoom_box)
                            .appearance(false)
                            .h(px(29.))
                            .p_0()
                            .text_size(px(12.76))
                            .line_height(px(16.))
                            .text_color(rgb(INK)),
                    ),
            )
            .child(
                row()
                    .id("reader-zoom-toggle")
                    .debug_selector(|| "reader-zoom-toggle".into())
                    .w(px(32.))
                    .h(px(29.))
                    .justify_center()
                    .cursor_pointer()
                    .tooltip(|w, cx| {
                        gpui_component::tooltip::Tooltip::new("Zoom choices").build(w, cx)
                    })
                    .child(icon(
                        if self.strip.zoom_menu {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        },
                        0x817f7f,
                        15.,
                    ))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.strip.zoom_menu ^= true;
                        cx.notify()
                    })),
            );
        let mut segment = row()
            .gap(px(3.))
            .bg(rgb(DARK))
            .rounded_full()
            .p(px(3.))
            .w_full();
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
                .px(px(10.))
                .h(px(29.))
                .flex_1()
                .text_size(px(14.5))
                .whitespace_nowrap()
                .debug_selector(move || id.into())
                .when(v == pinned, |el| el.font_weight(FontWeight::SEMIBOLD))
                .when(v != pinned, |el| el.bg(rgb(DARK)).text_color(rgb(0x817f7f))),
            )
        }
        let mut body = col().relative().w_full().max_w(px(680.)).px(px(20.)).gap_0()
            .child(row().gap(px(14.)).pt(px(16.)).pb(px(18.))
                .child(control("reader-settings-close","arrow-left",false,false,cx, Self::close_reading_settings))
                .child(div().font_family(PIXEL).text_size(px(18.85)).line_height(px(22.))
                    .text_color(white()).child("Reading settings")))
            .child(setting_field("Zoom", "Fit page suits the window: the full width of a phone, a comfortable column on a big screen. Pick a percentage to make it smaller or larger. Ctrl and the mouse wheel, or + and -, also zoom.",
                row().w_full().justify_end().child(field)))
            .child(setting_field("Controls","The bars with the chapter, the settings and your place can hide while you read, or stay on the screen.",segment));
        if self.strip.zoom_menu {
            let mut menu = col()
                .id("zoom-list")
                .overflow_y_scroll()
                .w_full()
                .max_h(px((h * 0.5 - 14.).min(h - 160.)))
                .gap(px(2.))
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.strip.zoom_menu = false;
                    cx.notify()
                }));
            for z in [100, 25, 50, 75, 90, 125, 150, 200, 300, 400, 500] {
                if z == 25 {
                    menu = menu.child(
                        div()
                            .flex_none()
                            .h(px(1.))
                            .my(px(5.))
                            .mx(px(6.))
                            .bg(rgb(THIRD)),
                    );
                }
                menu = menu.child(
                    row()
                        .id(("reader-zoom", z as usize))
                        .debug_selector(move || format!("reader-zoom-{z}"))
                        .h(px(35.))
                        .w_full()
                        .flex_none()
                        .px(px(12.))
                        .cursor_pointer()
                        .rounded(px(13.))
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
            body = body.child(menu_in(
                menu_surface()
                    .absolute()
                    .right(px(20.))
                    .w(px(field_width))
                    .child(menu),
                "reader-zoom-open",
                135.,
                self.settings.animations,
            ))
        }
        col().size_full().bg(rgb(BG)).items_center().child(body)
    }
    fn chapter_menu(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let count = self.db.find(&self.book).map_or(0, |b| b.chapters.len());
        let width = 220_f32.min(w - 12.);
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
                            .h(px(35.))
                            .mb(px(2.))
                            .w_full()
                            .px(px(12.))
                            .justify_between()
                            .rounded(px(13.))
                            .cursor_pointer()
                            .when(s.chapter == chapter.key, |r| r.bg(rgb(THIRD)))
                            .hover(|r| r.bg(rgb(SUB)))
                            .child(div().truncate().child(chapter_label(chapter)))
                            .when(progress.is_some_and(|p| p.is_read(&chapter.key)), |r| {
                                r.child(icon("check", 0x7fd18b, 14.))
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
        .h(px((count as f32 * 37. - 2.).min(h * 0.6 - 14.)))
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
            .child(menu_in(
                menu_surface()
                    .absolute()
                    .left(px((w - width) * 0.5))
                    .w(px(width))
                    .child(list)
                    .when(count as f32 * 37. > h * 0.6 - 12., |el| {
                        el.pr(px(18.))
                            .child(div().absolute().inset_0().child(styled_scrollbar(
                                Scrollbar::vertical(&self.strip.menu).id("reader-chapter-scroll"),
                            )))
                    }),
                "reader-chapter-open",
                55.,
                self.settings.animations,
            ))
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
            .mt(px(12.))
            .when_some(chapter(false), |r, prev| {
                r.child(
                    button_base(cx, "reader-prev-chapter", false, |s, _| {
                        s.step_chapter(false)
                    })
                    .gap(px(8.))
                    .h(px(38.))
                    .text_size(px(14.5))
                    .child(icon("arrow-left", INK, 16.))
                    .child(format!("Previous · {prev}")),
                )
            })
            .map(|r| {
                if let Some(n) = &next {
                    r.child(
                        button_base(cx, "reader-next-chapter", true, |s, _| s.step_chapter(true))
                            .gap(px(8.))
                            .h(px(38.))
                            .text_size(px(14.5))
                            .child(format!("Next · {n}"))
                            .child(icon("arrow-right", DARK, 16.)),
                    )
                } else {
                    r.child(
                        button_base(cx, "reader-end-back", false, |s, _| s.go(s.strip.back))
                            .debug_selector(|| "reader-end-back".into())
                            .gap(px(8.))
                            .h(px(38.))
                            .text_size(px(14.5))
                            .child(icon("arrow-left", INK, 16.))
                            .child("Back to your library"),
                    )
                }
            });
        col()
            .absolute()
            .left_0()
            .w(px(self.strip.layout.width))
            .top(px(self.strip.layout.total() - self.strip.layout.y))
            .occlude()
            .gap(px(4.))
            .pt(px(56.))
            .items_center()
            .child(
                div()
                    .font_family(PIXEL)
                    .text_size(px(18.125))
                    .line_height(px(22.))
                    .mb(px(10.))
                    .text_color(white())
                    .child(format!("End of {label}")),
            )
            .when(next.is_none(), |el| {
                el.child(
                    div()
                        .text_color(rgb(0x817f7f))
                        .line_height(px(17.))
                        .mb(px(14.))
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
                    .text_size(px(14.5))
                    .line_height(px(17.))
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
                            .text_size(px(13.775))
                            .line_height(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.325))
                            .line_height(px(15.))
                            .text_color(rgb(0x817f7f))
                            .child(format!(
                                "{}%",
                                percent_finished(self.strip.layout.fraction())
                            )),
                    ),
            );
        [header, footer]
    }
    /// Older downloads lack a quality tag. Inspect their headers once on a
    /// background thread, without holding up the first visible page. The task
    /// belongs to this reading session and is dropped when leaving the book.
    fn inspect_quality(&mut self, cx: &mut Context<Self>) {
        if self.strip.quality.is_some()
            || self
                .db
                .reading_of(&self.book)
                .is_some_and(|p| p.prefs.hide_small_banner)
        {
            return;
        }
        let Some(book) = self.db.find(&self.book) else {
            return;
        };
        let id = book.id.clone();
        let chapters = book.chapters.clone();
        let files = service::files(&service::paths(), &self.settings);
        let pending = cx.background_executor().spawn(async move {
            mangapoint_desktop_core::reading::improvable(&files, &id, &chapters)
        });
        self.strip.quality = Some(cx.spawn(async move |view, cx| {
            let keys = pending.await;
            if !keys.is_empty() {
                let _ = view.update(cx, |s, cx| {
                    s.strip.improve = keys;
                    cx.notify()
                });
            }
        }));
    }
    fn quality_banner(&self, w: f32, cx: &Context<Self>) -> Div {
        let width = (w * 0.94).min(760.);
        row()
            .absolute()
            .bottom(px(18.))
            .left(px((w - width) * 0.5))
            .w(px(width))
            .items_center()
            .gap(px(10.))
            .rounded(px(13.))
            .bg(rgba(0xe3b3411a))
            .border_1()
            .border_color(rgba(0xe3b34166))
            .px(px(14.))
            .py(px(10.))
            .child(icon("info", INK, 16.).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.36))
                    .line_height(px(17.))
                    .child(mangapoint_desktop_core::reading::SMALL_PAGES_BANNER),
            )
            .child(
                button_base(cx, "reader-banner-download", true, |s, _| {
                    let keys = std::mem::take(&mut s.strip.improve);
                    s.redownload_original(&keys);
                })
                .debug_selector(|| "reader-banner-download".into())
                .gap(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon("download", DARK, 15.))
                .child("Download again"),
            )
            .child(
                button_base(cx, "reader-banner-dismiss", false, |s, _| {
                    s.strip.improve.clear();
                    s.db.with_reading(&s.book, |p| p.prefs.hide_small_banner = true);
                    s.strip.saved = None;
                    s.flush_reader();
                })
                .debug_selector(|| "reader-banner-dismiss".into())
                .bg(transparent_black())
                .w(px(47.))
                .px_0()
                .tooltip(|w, cx| {
                    gpui_component::tooltip::Tooltip::new("Close this note").build(w, cx)
                })
                .child(icon("x", INK, 15.)),
            )
    }
    fn gone(&self, removed: bool, cx: &Context<Self>) -> Div {
        let (title, text) = if removed {
            (
                "This series is not in your library any more",
                "It was removed while you were reading it.",
            )
        } else {
            (
                "Nothing downloaded to read",
                "Every chapter of this series was deleted from this computer.",
            )
        };
        col()
            .bg(black())
            .size_full()
            .justify_center()
            .items_center()
            .child(illustrations::idle(self.sprite_time()))
            .child(div().font_family(PIXEL).text_size(px(16.)).child(title))
            .child(div().text_color(rgb(0x817f7f)).child(text))
            .child(
                button_base(cx, "reader-gone-back", true, move |s, _| {
                    s.go(if removed { Library } else { s.strip.back })
                })
                .debug_selector(|| "reader-gone-back".into())
                .gap_2()
                .child(icon("arrow-left", DARK, 16.))
                .child("Back"),
            )
    }
    fn chapter_placeholder(&self, label: &str, window: &mut Window, cx: &Context<Self>) -> Div {
        let base = col().absolute().inset_0().justify_center().items_center();
        if self.strip.request.is_some() {
            if self.settings.animations == library::Animations::Clean {
                window.request_animation_frame();
            }
            return base
                .debug_selector(|| "reader-opening".into())
                .child(illustrations::loader(self.sprite_time(), 120.))
                .child(format!("Opening {label}…"));
        }
        base.justify_start()
            .pt(px(56.))
            .gap_1()
            .child(
                div()
                    .text_size(px(20.))
                    .text_color(white())
                    .font_weight(FontWeight::BOLD)
                    .child(format!("{label} could not be opened")),
            )
            .child(
                div()
                    .text_color(rgb(0x817f7f))
                    .child("Its files could not be read from this computer."),
            )
            .child(
                button_base(cx, "reader-retry", false, |s, _| s.request_pages())
                    .debug_selector(|| "reader-retry".into())
                    .mt(px(14.))
                    .gap_2()
                    .child(icon("rotate-cw", INK, 16.))
                    .child("Try again"),
            )
    }
    pub fn reader(&mut self, w: f32, h: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let book = self.db.find(&self.book);
        if book.is_none_or(|b| b.chapters.is_empty()) {
            return self.gone(book.is_none(), cx);
        }
        let last = self.adjacent(true).is_none();
        let tail = if last { 289. } else { 254. } + if w < 400. { 44. } else { 0. };
        self.strip.layout.fit(w, h, self.strip.zoom, tail);
        self.tick_reader(window, cx);
        self.inspect_quality(cx);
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
            .debug_selector(|| "reader-stage".into())
            .absolute()
            .top_0()
            .left_0()
            .w(px(l.width))
            .h(px(l.height))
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
                    .left(px(((l.width - l.column) / 2. + l.pan).round()))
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
                            .gap(px(10.))
                            .text_color(rgb(0x817f7f))
                            .border_1()
                            .border_color(rgb(THIRD))
                            .child(icon("triangle-alert", 0x817f7f, 20.))
                            .child(format!("Page {} could not be shown.", i + 1))
                            .child(
                                row()
                                    .id(("retry-page", i))
                                    .debug_selector(move || format!("reader-retry-page-{i}"))
                                    .rounded_full()
                                    .px_4()
                                    .h(px(34.))
                                    .bg(rgb(THIRD))
                                    .text_color(rgb(INK))
                                    .text_size(px(13.))
                                    .cursor_pointer()
                                    .child(icon("rotate-cw", INK, 14.))
                                    .child("Retry")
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
        if self.pages.is_empty() {
            root = root.child(self.chapter_placeholder(&label, window, cx));
        } else {
            if l.total() - l.y < l.height {
                root = root.child(self.end_card(&label, cx))
            }
            let over = (l.column - l.width).max(0.);
            if l.limit() > 0. || over > 0. {
                let handle = StripScroll {
                    viewport: size(px(w), px(h)),
                    content: size(px(w + over), px(h + l.limit())),
                    offset: gpui::point(px(l.pan - over * 0.5), px(-l.y)),
                    pending: self.strip.seek.clone(),
                };
                root = root.child(div().absolute().inset_0().child(styled_scrollbar(
                    Scrollbar::new(&handle).id("reader-scrollbar"),
                )));
            }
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
        if !self.strip.improve.is_empty() {
            root = root.child(self.quality_banner(w, cx));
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
        assert_eq!(layout.pan, 294.);
        layout.fit(560., 780., 100, 250.);
        assert_eq!(layout.column, 548.);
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
