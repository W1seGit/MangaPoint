use super::*;
pub use crate::dialogs::{Tone, modal_actions, modal_button};
use std::{borrow::Cow, sync::OnceLock};
pub const BG: u32 = 0x1e1916;
pub const DARK: u32 = 0x161210;
pub const SUB: u32 = 0x3b2f2a;
pub const THIRD: u32 = 0x45362e;
pub const INK: u32 = 0xaa8d7e;
pub const LIGHT: u32 = 0xd9c5b9;
pub const PIXEL: &str = "Pixelify Sans";
pub fn tabular_numbers() -> FontFeatures {
    static FEATURES: std::sync::LazyLock<FontFeatures> =
        std::sync::LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));
    FEATURES.clone()
}

pub fn load_fonts(cx: &App) {
    macro_rules! fonts{($($file:literal),*)=>{vec![$(Cow::Borrowed(&include_bytes!(concat!("../fonts/",$file,".ttf"))[..])),*]}}
    cx.text_system()
        .add_fonts(fonts!(
            "inter-latin",
            "inter-latin-ext",
            "inter-cyrillic",
            "pixelify-sans-latin",
            "pixelify-sans-latin-ext",
            "pixelify-sans-cyrillic"
        ))
        .expect("bundled fonts");
}
macro_rules! art {
    ($file:literal,$active:expr) => {{
        static CACHE: [OnceLock<Arc<Image>>; 2] = [OnceLock::new(), OnceLock::new()];
        let active: bool = $active;
        CACHE[active as usize]
            .get_or_init(|| {
                let svg = include_str!(concat!("../../../crates/ui/assets/svg/", $file, ".svg"))
                    .replace("currentColor", if active { "#161210" } else { "#aa8d7e" });
                Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
            })
            .clone()
    }};
}
fn drift(time: f32, right: bool) -> f32 {
    let step = if right { 0.75 } else { 1. };
    let phase = (((time - 3.).max(0.) / step).floor() as i32) % 48;
    let offset = if phase < 12 {
        phase
    } else if phase < 36 {
        24 - phase
    } else {
        phase - 48
    };
    offset as f32 * 14. / 12. * if right { 1. } else { -1. }
}
pub(super) fn ease(t: f32, control: [f32; 4]) -> f32 {
    let [x1, y1, x2, y2] = control;
    let cubic = |u: f32, a: f32, b: f32| {
        3. * (1. - u) * (1. - u) * u * a + 3. * (1. - u) * u * u * b + u * u * u
    };
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let m = (lo + hi) * 0.5;
        if cubic(m, x1, x2) < t { lo = m } else { hi = m }
    }
    cubic(lo, y1, y2)
}
pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(super) struct Transition<T> {
    from: T,
    to: T,
    start: Instant,
}
impl<T: Copy + PartialEq> Transition<T> {
    pub fn still(value: T, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
        }
    }

    pub fn sample(
        &mut self,
        target: T,
        now: Instant,
        seconds: f32,
        curve: [f32; 4],
        mix: fn(T, T, f32) -> T,
    ) -> T {
        if self.from == self.to && self.to == target {
            return target;
        }
        let t = now.duration_since(self.start).as_secs_f32() / seconds;
        let current = if t >= 1. || self.from == self.to {
            self.from = self.to;
            self.to
        } else {
            mix(self.from, self.to, ease(t, curve))
        };
        if self.to != target {
            *self = Self {
                from: current,
                to: target,
                start: now,
            };
        }
        current
    }
}

/// Animate a scalar for the lifetime of the enclosing GPUI element. A new
/// target starts at the current presentation value, including mid-gesture.
/// No task, timer, or retained entry is required when the control disappears.
pub fn animate_value(
    key: &'static str,
    target: f32,
    seconds: f32,
    curve: [f32; 4],
    window: &mut Window,
    cx: &App,
) -> f32 {
    let now = cx.background_executor().now();
    window.with_global_id(key.into(), |id, window| {
        window.with_element_state(id, |old: Option<Transition<f32>>, window| {
            let mut state = old.unwrap_or_else(|| Transition::still(target, now));
            let value = state.sample(target, now, seconds, curve, lerp);
            if state.from != state.to {
                window.request_animation_frame();
            }
            (value, state)
        })
    })
}

pub fn mix_color(from: u32, to: u32, amount: f32) -> Rgba {
    rgb(from).blend(rgba(
        (to << 8) | (255. * amount.clamp(0., 1.)).round() as u32,
    ))
}
/// Track pointer changes using the enclosing element ID. The caller
/// samples its transitions while it renders.
pub fn track_hover(
    item: Stateful<Div>,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, bool) {
    let over = window.use_state(cx, |_, _| false);
    let hovered = *over.read(cx);
    let item = item.on_hover(move |over_now, _, cx| {
        over.update(cx, |old, cx| {
            if *old != *over_now {
                *old = *over_now;
                cx.notify();
            }
        })
    });
    (item, hovered)
}

/// The three zoom controls share their focus ring, toggle and reversible
/// chevron motion. Keep the text input mounted while the menu changes.
#[derive(IntoElement)]
pub struct ZoomField {
    pub body: Div,
    pub toggle: Stateful<Div>,
    pub open: bool,
    pub field: Option<Entity<InputState>>,
}

impl RenderOnce for ZoomField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let active = self.open
            || self
                .field
                .is_some_and(|f| f.focus_handle(cx).is_focused(window));
        let ease = [0.25, 0.1, 0.25, 1.];
        let edge = animate_value("zoom-border", f32::from(active), 0.18, ease, window, cx);
        let angle = animate_value("zoom-chevron", f32::from(self.open), 0.2, ease, window, cx);
        let hovered = window.use_state(cx, |_, _| false);
        let tint = if *hovered.read(cx) { INK } else { 0x817f7f };
        self.body
            .bg(rgb(SUB))
            .rounded(px(8.))
            .border_1()
            .border_color(mix_color(0x5a4739, INK, edge))
            .overflow_hidden()
            .child(
                self.toggle
                    .role(Role::Button)
                    .aria_label("Zoom choices")
                    .aria_expanded(self.open)
                    .tab_index(0)
                    .focus_visible(button::focus_outline)
                    .tooltip(tip("Zoom choices"))
                    .cursor_pointer()
                    .justify_center()
                    .w(px(32.))
                    .h_full()
                    .flex_none()
                    .on_hover(move |over, _, cx| {
                        hovered.update(cx, |value, cx| {
                            *value = *over;
                            cx.notify();
                        })
                    })
                    .child(
                        illustrations::icon("chevron-down", tint, 15.).with_transformation(
                            Transformation::rotate(radians(angle * std::f32::consts::PI)),
                        ),
                    ),
            )
    }
}

impl Point {
    /// Typing also reveals the choices. Only move focus off the input
    /// when the user explicitly opens the list with the toggle.
    pub fn zoom_choices(&self, menu: impl IntoElement, typing: bool, cx: &App) -> AnyElement {
        use gpui_component::FocusTrapElement;
        let list = div()
            .id("zoom-list")
            .role(Role::ListBox)
            .flex_none()
            .child(menu);
        if typing {
            list.into_any_element()
        } else {
            let (index, scope) = self.dialogs.mount(cx);
            list.tab_group()
                .focus_trap(("zoom-choices", index), &scope)
                .into_any_element()
        }
    }
}

/// The dismiss mark opens inside the tag, so neighbors only move as far as
/// the mark has expanded. The entire tag stays clickable during the transition.
#[derive(IntoElement)]
pub struct Tag(pub SharedString);

impl RenderOnce for Tag {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = window.use_state(cx, |_, _| false);
        let t = animate_value(
            "tag",
            f32::from(*hovered.read(cx)),
            0.15,
            [0.25, 0.1, 0.25, 1.],
            window,
            cx,
        );
        row()
            .id("chip")
            .h(px(24.))
            .gap_0()
            .px(px(11.))
            .rounded_full()
            .bg(mix_color(THIRD, 0x52413a, t))
            .text_size(px(11.89))
            .line_height(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .child(self.0)
            .child(
                div()
                    .ml(px(4. * t))
                    .w(px(12. * t))
                    .opacity(t)
                    .overflow_hidden()
                    .child(illustrations::icon("x", INK, 11.)),
            )
            .on_hover(move |v, _, cx| {
                hovered.update(cx, |old, cx| {
                    if *old != *v {
                        *old = *v;
                        cx.notify();
                    }
                })
            })
    }
}

pub fn row() -> Div {
    div().flex().items_center().gap_3()
}
pub fn col() -> Div {
    div().flex().flex_col().gap_3()
}
pub fn label(s: impl Into<SharedString>) -> Div {
    div()
        .font_family(PIXEL)
        .text_size(px(28.))
        .text_color(white())
        .child(s.into())
}
pub use crate::button::{Button, Control, Effect, button, button_base, button_icon};
/// The native search field's clear affordance stays visible after blur.
pub fn clear_search(id: impl Into<SharedString>, field: &Entity<InputState>) -> Stateful<Div> {
    let field = field.clone();
    let id = id.into();
    let glyph=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14">
        <path fill="white" fill-rule="evenodd" d="M0 7 5 2H13Q14 2 14 3V11Q14 12 13 12H5Z M6 5.5 7 4.5 8.5 6 10 4.5 11 5.5 9.5 7 11 8.5 10 9.5 8.5 8 7 9.5 6 8.5 7.5 7Z"/>
    </svg>"#;
    row()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .flex_none()
        .h(px(30.))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            field.update(cx, |state, cx| {
                // This is a user edit. Refresh subscribers and preserve undo.
                state.replace_all("", window, cx);
                state.focus(window, cx);
            })
        })
        .child(
            svg()
                .size(px(14.))
                .text_color(rgb(INK))
                .data(glyph.as_slice()),
        )
}

/// A search input keeps its clear button when focus moves to a range
/// or sort control. Clearing it restores focus for the next query.
pub fn table_filter(
    field: &Entity<InputState>,
    id: impl Into<SharedString>,
    chapters: bool,
    cx: &App,
) -> Div {
    let id = id.into();
    let name = if chapters {
        "Filter chapters"
    } else {
        "Filter your library"
    };
    row()
        .h(px(35.))
        .gap(px(8.))
        .px(px(14.))
        .rounded(px(13.))
        .bg(rgb(SUB))
        .when(chapters, |v| {
            v.pl(px(12.))
                .child(illustrations::icon("list-filter", 0x817f7f, 16.))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .debug_selector({
                    let id = id.clone();
                    move || id.to_string()
                })
                .child(
                    Input::new(field)
                        .aria_label(name)
                        .appearance(false)
                        .focus_bordered(false)
                        .text_color(rgb(INK))
                        .text_size(px(14.5))
                        .p_0(),
                ),
        )
        .when(!field.read(cx).value().is_empty(), |v| {
            v.child(clear_search(format!("clear-{id}"), field))
        })
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

pub fn field_help(name: &'static str, tip: impl Into<SharedString>) -> Stateful<Div> {
    let tip = tip.into();
    div()
        .id(name)
        .flex_none()
        .child(illustrations::icon("circle-help", 0x817f7f, 15.))
        .tooltip(move |window, cx| {
            gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
        })
}
pub fn setting_field(name: &'static str, tip: &'static str, control: impl IntoElement) -> Div {
    row()
        .min_h(px(66.))
        .py(px(12.))
        .gap(px(28.))
        .child(
            row()
                .line_height(px(17.))
                .flex_1()
                .min_w(px(104.))
                .gap(px(6.))
                .child(div().min_w_0().font_weight(FontWeight::MEDIUM).child(name))
                .child(field_help(name, tip)),
        )
        .child(div().w(px(440.)).min_w_0().child(control))
}
/// Anchor the deferred menu to the lower edge of the field, even when
/// its contents wrap to more than one line. Keep its height out of layout.
pub fn reader_menu(list: impl IntoElement, gap: f32) -> Div {
    div().relative().w_full().h_0().flex_none().child(
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .offset(point(px(0.), px(gap)))
                .snap_to_window_with_margin(px(12.))
                .child(list),
        )
        .with_priority(2),
    )
}

pub fn menu_surface() -> Div {
    col()
        .p(px(6.))
        .gap(px(2.))
        .bg(rgb(DARK))
        .border_1()
        .border_color(rgb(0x292929))
        .rounded(px(18.))
        .occlude()
        .shadow(vec![BoxShadow {
            inset: false,
            color: rgba(0x00000099).into(),
            offset: gpui::point(px(0.), px(14.)),
            blur_radius: px(19.),
            spread_radius: px(0.),
        }])
}

pub fn menu_in(
    menu: Div,
    id: &'static str,
    top: f32,
    animations: library::Animations,
) -> AnyElement {
    if animations != library::Animations::Clean {
        return menu.top(px(top)).into_any_element();
    }
    menu.with_animation(
        id,
        Animation::new(std::time::Duration::from_millis(160))
            .with_easing(|t| ease(t, [0., 0., 0.58, 1.])),
        move |el, t| el.opacity(t).top(px(top - 6. * (1. - t))),
    )
    .into_any_element()
}

pub fn find_series(cx: &Context<Point>) -> Button {
    button_base(cx, "find-series", true, |s, _| s.go(Search))
        .debug_selector(|| "find-series".into())
        .h(px(38.))
        .gap_2()
        .child(illustrations::icon("search", DARK, 16.))
        .child("Find a series")
}
impl Point {
    pub fn sprite_time(&self) -> u64 {
        if self.settings.animations == library::Animations::Clean {
            self.started.elapsed().as_millis() as u64
        } else {
            0
        }
    }
    /// Idle pixel art needs a single wakeup at the next discrete pose. Switching
    /// screens drops the previous task, including a long wait for a cloud step.
    pub fn schedule_sprite(&mut self, cx: &mut Context<Self>) {
        let ms = self.started.elapsed().as_millis() as u64;
        let delay = if self.settings.animations != library::Animations::Clean {
            None
        } else if self.setup.active() {
            Some(self.setup.next_frame(ms))
        } else if (self.page == Planner && self.planner.showing_empty_table())
            || (matches!(self.page, Book | Chapters) && self.series.resting())
            || (self.page == Library
                && self
                    .shelf
                    .indices
                    .as_ref()
                    .is_some_and(|rows| rows.is_empty()))
        {
            Some(3000 - ms % 3000)
        } else if self.page == Library && self.shelf.missing_cover() {
            Some(illustrations::poster_frame(ms).1)
        } else if self.page == Search && self.finder.submitted.is_empty() {
            Some(if ms < 3000 {
                3000 - ms
            } else {
                let drift = ms - 3000;
                (750 - drift % 750).min(1000 - drift % 1000)
            })
        } else {
            None
        };
        let Some(delay) = delay else {
            self.sprite_timer = None;
            return;
        };
        let deadline = self.started + std::time::Duration::from_millis(ms + delay);
        if self
            .sprite_timer
            .as_ref()
            .is_some_and(|(at, _)| *at == deadline)
        {
            return;
        }
        self.sprite_timer = Some((
            deadline,
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(deadline.saturating_duration_since(Instant::now()))
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if s.sprite_timer
                        .as_ref()
                        .is_some_and(|(at, _)| *at == deadline)
                    {
                        s.sprite_timer = None;
                        cx.notify()
                    }
                });
            }),
        ));
    }
    pub fn time(&self) -> f32 {
        if self.settings.animations == library::Animations::Snappy {
            10.
        } else {
            self.started.elapsed().as_secs_f32()
        }
    }
    pub fn engine_meter(&self) -> Div {
        let phase = (self.started.elapsed().as_secs_f32() / 1.1).fract();
        let advance = if self.settings.animations == library::Animations::Clean {
            ease(phase, [0.42, 0., 0.58, 1.])
        } else {
            0.5
        };
        let progress = match self.boot {
            BootState::Starting { percent, .. } => percent,
            _ => None,
        };
        div()
            .debug_selector(|| "engine-meter".into())
            .w_full()
            .h(px(6.))
            .rounded_full()
            .overflow_hidden()
            .bg(rgb(THIRD))
            .child(
                div()
                    .debug_selector(|| "engine-meter-fill".into())
                    .h_full()
                    .bg(rgb(INK))
                    .relative()
                    .w(relative(progress.map_or(0.35, |p| f32::from(p) / 100.)))
                    .when(progress.is_none(), |bar| {
                        bar.left(relative(1.35 * advance - 0.35))
                    }),
            )
    }

    pub fn engine_screen(&self, cx: &Context<Self>) -> Div {
        let title = |text: &'static str| {
            div()
                .font_family(PIXEL)
                .text_color(rgb(0xffffff))
                .text_size(px(27.55))
                .line_height(px(33.))
                .mb(px(4.))
                .child(text)
        };
        let mut body = col()
            .w(px(420.))
            .max_w_full()
            .items_center()
            .gap_0()
            .p(px(30.))
            .text_center()
            .line_height(px(21.))
            .text_color(rgb(0x817f7f));
        match &self.boot {
            BootState::Failed(message) => {
                body = body
                    .child(title("Something went wrong"))
                    .child(
                        div()
                            .w_full()
                            .rounded(px(13.))
                            .my(px(10.))
                            .px(px(15.))
                            .py(px(11.))
                            .border_1()
                            .border_color(rgba(0xf0787866))
                            .bg(rgba(0xf078781a))
                            .text_color(rgb(0xf07878))
                            .child(message.clone()),
                    )
                    .child(
                        button_base(cx, "retry-engine", true, |s, _| s.start_engine())
                            .debug_selector(|| "retry-engine".into())
                            .child("Try again"),
                    );
            }
            BootState::Starting { message, .. } => {
                body = body.child(illustrations::walker(self.sprite_time(), 360.))
                    .child(title("MangaPoint"))
                    .child(div().mb(px(10.)).child(message.clone()))
                    .child(self.engine_meter().mt(px(18.)))
                    .child(div().mt(px(16.)).mb(px(10.)).text_size(px(12.47)).line_height(px(18.))
                        .child("The first start downloads the catalog engine (about 340 MB). This only happens once."));
            }
            _ => unreachable!("the shell or onboarding displays other startup states"),
        }
        col()
            .size_full()
            .items_center()
            .justify_center()
            .font_family("Inter")
            .text_size(px(14.5))
            .bg(rgb(BG))
            .child(
                div()
                    .id("engine-screen")
                    .max_h_full()
                    .overflow_y_scroll()
                    .child(body),
            )
    }

    pub fn engine_starting(&self) -> Div {
        let message = match &self.boot {
            BootState::Starting { message, .. } => message.as_str(),
            _ => "Starting the catalog engine…",
        };
        col()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(illustrations::idle(self.sprite_time()).mb(px(12.)))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(17.4))
                    .child("Getting the search ready"),
            )
            .child(div().text_color(rgb(0x817f7f)).child(message.to_owned()))
            .child(
                self.engine_meter()
                    .w(px(360.))
                    .max_w(relative(0.7))
                    .mt(px(10.))
                    .mb(px(8.)),
            )
            .child(
                div()
                    .text_color(rgb(0x817f7f))
                    .text_size(px(12.47))
                    .child("Your Library and downloads work in the meantime."),
            )
    }
    pub fn scenery(&self, w: f32, h: f32) -> Div {
        let t = self.time();
        let mut layer = div().absolute().inset_0().overflow_hidden();
        for (asset, x, y, width, ratio, delay, dx, dy) in [
            (
                art!("search-cloud-1", false),
                0.6944,
                0.0391,
                0.2556,
                160. / 368.,
                0.,
                0.6,
                0.,
            ),
            (
                art!("search-cloud-2", false),
                0.0611,
                0.0469,
                0.2222,
                152. / 320.,
                0.1,
                -0.6,
                0.,
            ),
            (
                art!("search-rock-1", false),
                0.6556,
                1.,
                0.3444,
                376. / 496.,
                0.15,
                0.,
                1.1,
            ),
            (
                art!("search-rock-2", false),
                0.,
                1.,
                0.3056,
                352. / 440.,
                0.25,
                0.,
                1.1,
            ),
        ] {
            let p = ease(
                (t - delay) / if dy == 0. { 0.9 } else { 0.8 },
                [0.2, 0.8, 0.2, 1.],
            );
            let p = p * (1. - self.motion.fly_out());
            let height = width * w * ratio;
            let offset = if dy == 0. && self.settings.animations == library::Animations::Clean {
                drift(t, dx > 0.)
            } else {
                0.
            };
            let top = if dy > 0. { h - height } else { y * h };
            layer = layer.child(
                img(asset)
                    .absolute()
                    .left(px(w * (x + dx * (1. - p)) + offset))
                    .top(px(top + height * dy * (1. - p)))
                    .w(px(width * w))
                    .h(px(height))
                    .opacity(p),
            );
        }
        layer
    }
    pub fn search_bar(
        &self,
        idle: bool,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut form = col().gap_0().w_full().items_center();
        let curve = [0.2, 0.8, 0.2, 1.];
        let arrived = ease((self.time() - 0.08) / 0.6, curve);
        let hero = if idle {
            1.
        } else if self.settings.animations == library::Animations::Clean {
            self.motion
                .results
                .map_or(0., |at| 1. - ease(at.elapsed().as_secs_f32() / 0.6, curve))
        } else {
            0.
        };
        if hero > 0. {
            let size = if w <= 1100. { 64. } else { 96. };
            let mut letters = row()
                .gap_0()
                .h(px(size * 1.2 * hero))
                .opacity(hero)
                .overflow_hidden()
                .font_family(PIXEL)
                .text_size(px(size))
                .text_color(white());
            for (i, c) in "MangaPoint".chars().enumerate() {
                let p = ease(
                    (self.time() - 0.12 - i as f32 * 0.045) / 0.6,
                    [0.34, 1.5, 0.64, 1.],
                );
                letters = letters.child(
                    div()
                        .relative()
                        .top(px(26. * (1. - p)))
                        .text_size(px(size * (0.8 + 0.2 * p)))
                        .opacity(p.min(1.))
                        .child(c.to_string()),
                );
            }
            form = form
                .pt(px((h / 2. - 270.).max(0.) * hero))
                .child(letters.mb(px((h * 0.12).clamp(40., 125.) * hero)));
        }
        let size = 31.
            * if self.pressed(5) {
                0.92
            } else {
                1. + 0.12 * self.hover_scale(5)
            };
        let submit = self
            .interactive(
                div()
                    .id("submit")
                    .role(Role::Button)
                    .aria_label("Search")
                    .track_focus(&self.finder.submit_focus)
                    .focus_visible(button::filled_focus_outline)
                    .cursor_pointer()
                    .rounded_full()
                    .size(px(31.))
                    .relative(),
                5,
                cx,
            )
            .on_click(cx.listener(|s, _, _, cx| {
                s.search(cx);
                cx.notify()
            }))
            .child(
                img(art!("search-button", false))
                    .absolute()
                    .size(px(size))
                    .left(px((31. - size) / 2.))
                    .top(px((31. - size) / 2.)),
            );
        form.flex_none().child(
            self.search_container(
                col()
                    .w_full()
                    .relative()
                    .top(px(18. * (1. - arrived) + 8. * (1. - hero)))
                    .opacity(arrived)
                    .max_w(px((1560. - 653. * hero) * (0.97 + 0.03 * arrived)))
                    .gap(px(28.))
                    .bg(rgb(SUB))
                    .rounded(px(25.))
                    .p(px(14.))
                    .pt(px(20.))
                    .child(
                        div()
                            .debug_selector(|| "query".into())
                            .h(px(24.))
                            .px_2()
                            .text_size(px(20.))
                            .relative()
                            .top(px(-4.))
                            .child(
                                Input::new(&self.query)
                                    .aria_label("Search")
                                    .text_color(rgb(INK))
                                    .text_size(px(20.))
                                    .line_height(px(24.))
                                    .h(px(24.))
                                    .p_0()
                                    .appearance(false),
                            ),
                    )
                    .child(
                        row()
                            .items_end()
                            .child(self.search_pills(window, cx))
                            .child(submit),
                    ),
                window,
                cx,
            ),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::ease;
    #[test]
    fn drift_is_stepped_and_periodic() {
        assert_eq!(super::drift(3.7, true), 0.);
        assert_eq!(super::drift(12., true), 14.);
        assert_eq!(super::drift(39., true), 0.);
        assert_eq!(super::drift(15., false), -14.);
    }
    #[test]
    fn easing_tracks_elapsed_time() {
        let curve = [0.2, 0.8, 0.2, 1.];
        assert_eq!(ease(-0.1, curve), 0.);
        assert_eq!(ease(1.1, curve), 1.);
        assert!((ease(0.5, curve) - 0.946).abs() < 0.01);
    }
}

use gpui_component::scroll::{Scrollbar, ScrollbarHandle};
/// Keep a full-height track beside sticky controls. The list owns its viewport
/// and scroll position, so dragging stays accurate as virtual rows are measured.
#[derive(Clone)]
struct PageScroll(ListState, Size<Pixels>);

impl ScrollbarHandle for PageScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        Bounds::new(gpui::point(px(0.), px(0.)), self.1)
    }
    fn offset(&self) -> gpui::Point<Pixels> {
        self.0.offset()
    }
    fn set_offset(&self, offset: gpui::Point<Pixels>) {
        // The final row may be taller than its estimate. Anchor the end
        // instead of positioning it with an out-of-date pixel offset.
        let limit = self.0.max_offset_for_scrollbar().y;
        if -offset.y >= limit - px(1.) && limit > px(0.) {
            self.0.scroll_to_end();
        } else {
            self.0.set_offset(offset);
        }
    }
    fn content_size(&self) -> Size<Pixels> {
        let h = self.0.content_size().height - self.0.viewport_bounds().size.height;
        size(self.1.width, self.1.height + h.max(px(0.)))
    }
    fn start_drag(&self) {
        self.0.start_drag()
    }
    fn end_drag(&self) {
        self.0.end_drag()
    }
}

pub fn page_scrollbar(id: &'static str, handle: &ListState, viewport: Size<Pixels>) -> Div {
    div().absolute().inset_0().child(styled_scrollbar(
        Scrollbar::vertical(&PageScroll(handle.clone(), viewport)).id(id),
    ))
}

pub fn styled_scrollbar(bar: gpui_component::scroll::Scrollbar) -> impl IntoElement {
    use gpui_component::scroll::ScrollbarMode;
    bar.mode(ScrollbarMode::Always)
        .viewport_from_layout()
        .max_fps(240)
        .styles(|s| {
            s.track(|t| t.width(px(12.)).bg(rgba(0).into()))
                .track_hover(|t| t.width(px(12.)).bg(rgba(0).into()))
                .track_active(|t| t.width(px(12.)).bg(rgba(0).into()))
                .thumb(|t| t.bg(rgb(THIRD)).width(px(4.)).inset(px(4.)).radius(px(9.)))
                .thumb_hover(|t| t.bg(rgb(INK)).width(px(4.)).inset(px(4.)).radius(px(9.)))
                .thumb_active(|t| t.bg(rgb(INK)).width(px(4.)).inset(px(4.)).radius(px(9.)))
        })
}

pub fn checkbox(on: bool) -> Div {
    div()
        .flex_none()
        .size(px(15.))
        .rounded(px(4.))
        .bg(rgb(if on { INK } else { 0x2b2b2b }))
        .when(!on,|v|v.border_1().border_color(rgb(0x464646)))
        .when(on, |el| {
            // The desktop checkbox has a thicker, edge-to-edge tick than
            // the Lucide check used on action buttons.
            el.child(svg().size_full().text_color(white()).data(
                br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 15 15"><path d="M4.5 6.8L8 10.2L16 2.2" fill="none" stroke="white" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>"#.as_slice()
            ))
        })
}
