use super::*;
use std::{borrow::Cow, sync::OnceLock};
pub const BG: u32 = 0x1e1916;
pub const DARK: u32 = 0x161210;
pub const SUB: u32 = 0x3b2f2a;
pub const THIRD: u32 = 0x45362e;
pub const INK: u32 = 0xaa8d7e;
pub const LIGHT: u32 = 0xd9c5b9;
pub const PIXEL: &str = "Pixelify Sans";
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
pub fn button(
    cx: &Context<Point>,
    text: impl Into<SharedString>,
    active: bool,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    let text = text.into();
    button_base(cx, text.clone(), active, click).child(text)
}
pub fn button_base(
    cx: &Context<Point>,
    id: impl Into<SharedString>,
    active: bool,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .cursor_pointer()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(34.))
        .px_4()
        .rounded_full()
        .text_size(px(14.))
        .bg(rgb(if active { INK } else { THIRD }))
        .text_color(rgb(if active { DARK } else { INK }))
        .hover(move |el| {
            if active {
                el.bg(rgb(0xbfa395))
            } else {
                el.bg(rgb(0x52413a)).text_color(rgb(LIGHT))
            }
        })
        .active(|el| el.relative().top(px(1.)))
        .on_click(cx.listener(move |s, _, _, cx| {
            click(s, cx);
            cx.notify()
        }))
}
impl Point {
    /// Idle pixel art needs a single wakeup at the next discrete pose. Switching
    /// screens drops the previous task, including a long wait for a cloud step.
    pub fn schedule_sprite(&mut self, cx: &mut Context<Self>) {
        let ms = self.started.elapsed().as_millis() as u64;
        let delay = if self.settings.animations != library::Animations::Clean {
            None
        } else if self.setup.active() {
            Some(self.setup.next_frame(ms))
        } else if self.page == Library && self.db.series.is_empty() {
            Some(3000 - ms % 3000)
        } else if self.page == Search && self.hits.is_empty() {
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
    pub fn search_bar(&self, idle: bool, w: f32, h: f32, cx: &Context<Self>) -> Div {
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
        form.child(
            col()
                .w_full()
                .relative()
                .top(px(18. * (1. - arrived)))
                .opacity(arrived)
                .max_w(px((1560. - 653. * hero) * (0.97 + 0.03 * arrived)))
                .gap(px(28.))
                .bg(rgb(SUB))
                .rounded(px(25.))
                .p(px(14.))
                .pt(px(20.))
                .shadow_lg()
                .child(
                    div()
                        .debug_selector(|| "query".into())
                        .h(px(24.))
                        .px_2()
                        .text_size(px(20.))
                        .child(
                            Input::new(&self.query)
                                .text_size(px(20.))
                                .line_height(px(24.))
                                .h(px(24.))
                                .p_0()
                                .appearance(false)
                                .cleanable(true),
                        ),
                )
                .child(
                    row()
                        .child(
                            button(
                                cx,
                                if self.sort {
                                    "Sort: A–Z"
                                } else {
                                    "Sort: Most sources"
                                },
                                false,
                                |s, _| {
                                    s.sort = !s.sort;
                                    if s.sort {
                                        s.hits.sort_by_key(|h| h.title.to_lowercase())
                                    } else {
                                        s.hits.sort_by_key(|h| std::cmp::Reverse(h.members.len()))
                                    }
                                },
                            )
                            .h(px(29.))
                            .px_3()
                            .text_color(rgb(0x817f7f)),
                        )
                        .child(
                            button(cx, "Sources", false, |s, _| s.go(Sources))
                                .h(px(29.))
                                .px_3()
                                .bg(rgb(0x2a211d)),
                        )
                        .when(!idle, |r| {
                            r.child(
                                div()
                                    .id("clear-search")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(rgb(THIRD))
                                    .hover(|e| e.text_color(rgb(LIGHT)))
                                    .child("Clear")
                                    .on_click(cx.listener(|s, _, window, cx| {
                                        s.query.update(cx, |input, cx| {
                                            input.set_value("", window, cx)
                                        });
                                        s.hits.clear();
                                        s.covers.clear();
                                        s.go(Search);
                                        cx.notify()
                                    })),
                            )
                        })
                        .child(div().flex_1())
                        .child(submit),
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
