//! Short-lived notices keep their place above the dock across page changes.
//! A single timer wakes the UI for expiry. Between transitions there is no
//! frame loop, even if the pointer is holding a stack open.
use super::*;
use scene::*;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Success,
    Warning,
    Error,
}

impl Kind {
    fn lifetime(self) -> Duration {
        Duration::from_secs(match self {
            Self::Success => 4,
            Self::Warning => 7,
            Self::Error => 10,
        })
    }
    fn badge(self) -> (&'static str, u32) {
        match self {
            Self::Success => ("check", 0x7fd18b),
            Self::Warning => ("triangle-alert", 0xe3b341),
            Self::Error => ("x", 0xf08585),
        }
    }
}

struct Notice {
    id: usize,
    kind: Kind,
    text: SharedString,
    created: Instant,
    expires: Instant,
    leaving: Option<Instant>,
    rank: Tween,
}

#[derive(Default)]
struct Tween {
    from: f32,
    to: f32,
    start: Option<Instant>,
}
impl Tween {
    fn sample(&self, now: Instant, seconds: f32) -> f32 {
        let Some(at) = self.start else { return self.to };
        self.from
            + (self.to - self.from) * ease((now - at).as_secs_f32() / seconds, [0.2, 0.8, 0.2, 1.])
    }
    fn set(&mut self, now: Instant, value: f32, seconds: f32) {
        if self.to != value {
            self.from = self.sample(now, seconds);
            self.to = value;
            self.start = Some(now);
        }
    }
    fn moving(&self, now: Instant, seconds: f32) -> bool {
        self.start
            .is_some_and(|t| (now - t).as_secs_f32() < seconds)
    }
}

pub struct Notices {
    executor: BackgroundExecutor,
    stack: Vec<Notice>,
    next: usize,
    spread: Tween,
    timer: Option<(Instant, Task<()>)>,
}

impl Notices {
    pub fn new(cx: &App) -> Self {
        Self {
            executor: cx.background_executor().clone(),
            stack: vec![],
            next: 0,
            spread: Tween::default(),
            timer: None,
        }
    }
    fn push(&mut self, kind: Kind, text: SharedString) {
        if text.is_empty() {
            return;
        }
        match kind {
            Kind::Success => tracing::info!("{text}"),
            Kind::Warning | Kind::Error => tracing::warn!("{text}"),
        }
        let created = self.executor.now();
        self.stack
            .retain(|n| n.leaving.is_some() || n.text != text || n.kind != kind);
        if self.stack.len() == 8 {
            self.stack.remove(0);
        }
        self.next += 1;
        self.stack.push(Notice {
            id: self.next,
            kind,
            text,
            created,
            expires: created + kind.lifetime(),
            leaving: None,
            rank: Tween::default(),
        });
    }
    fn dismiss(&mut self, id: usize) {
        if let Some(n) = self
            .stack
            .iter_mut()
            .find(|n| n.id == id && n.leaving.is_none())
        {
            n.leaving = Some(self.executor.now());
        }
    }
    fn update(&mut self, now: Instant, cx: &mut Context<Point>) {
        let hold = self.spread.to > 0.;
        let exit = Duration::from_millis(340);
        let mut wake: Option<Instant> = None;
        self.stack.retain_mut(|n| {
            if n.leaving.is_none() && now >= n.expires {
                if hold {
                    n.expires = now + Duration::from_millis(800);
                } else {
                    n.leaving = Some(n.expires);
                }
            }
            let at = n.leaving.map_or(n.expires, |t| t + exit);
            if now >= at {
                return false;
            }
            wake = Some(wake.map_or(at, |prior| prior.min(at)));
            true
        });
        if self.stack.is_empty() {
            self.spread = Tween::default();
        }
        if wake != self.timer.as_ref().map(|(t, _)| *t) {
            self.timer = wake.map(|at| {
                let timer = self.executor.timer(at.saturating_duration_since(now));
                let task = cx.spawn(async move |this, cx| {
                    timer.await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                });
                (at, task)
            });
        }
    }

    fn view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Point>,
        fast: bool,
    ) -> Option<Stateful<Div>> {
        let now = self.executor.now();
        self.update(now, cx);
        if self.stack.is_empty() {
            return None;
        }
        let motion = if fast { 0.08 } else { 0.38 };
        let spread = self.spread.sample(now, motion);
        let gap = 9. + 77. * spread;
        let width = 380_f32.min(f32::from(window.viewport_size().width) - 40.);
        let mut host = div()
            .id("toast-stack")
            .occlude()
            .absolute()
            .right(px(20.))
            .bottom(px(88.))
            .font_family("Inter")
            .text_color(rgb(INK))
            .w(px(width))
            .h(px(76. + gap * (self.stack.len() - 1) as f32))
            .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                let now = s.notices.executor.now();
                s.notices.spread.set(now, f32::from(*over), motion);
                cx.notify()
            }));
        let mut moving = self.spread.moving(now, motion);
        let len = self.stack.len();
        for (index, n) in self.stack.iter_mut().enumerate() {
            let id = n.id;
            let level = (len - index - 1) as f32;
            n.rank.set(now, level, motion);
            let rank = n.rank.sample(now, motion);
            let scale = 1. - rank * 0.045 * (1. - spread);
            let age = (now - n.created).as_secs_f32();
            let entrance = if fast { 0.1 } else { 0.42 };
            let exit = if fast { 0.1 } else { 0.34 };
            let (slide, animating) = if let Some(t) = n.leaving {
                let p = (now - t).as_secs_f32() / exit;
                (1. - ease(p, [0.5, 0., 0.8, 0.4]), p < 1.)
            } else {
                (ease(age / entrance, [0.2, 0.9, 0.3, 1.]), age < entrance)
            };
            moving |= animating || n.rank.moving(now, motion);
            let opacity = slide * (1. - rank * 0.3 * (1. - spread)).max(0.);
            let (mark, color) = n.kind.badge();
            let units = |v: f32| px(v * scale);
            let badge = div()
                .absolute()
                .right(-units(7.))
                .bottom(units(2.))
                .flex()
                .items_center()
                .justify_center()
                .size(units(20.))
                .rounded_full()
                .border_2()
                .border_color(rgb(DARK))
                .bg(rgb(color))
                .child(illustrations::icon(mark, DARK, 12. * scale));
            let mascot = div()
                .relative()
                .flex_none()
                .w(units(44.))
                .h(units(58.))
                .child(illustrations::portrait())
                .child(badge);
            let line = row()
                .debug_selector(move || format!("toast-{id}"))
                .absolute()
                .right(px(width * ((1. - scale) * 0.5 - 1.2 * (1. - slide))))
                .bottom(px(gap * rank))
                .w(units(width))
                .h(units(76.))
                .opacity(opacity)
                .pl(units(10.))
                .pr(units(12.))
                .gap(units(12.))
                .bg(rgb(SUB))
                .rounded(units(14.))
                .border_1()
                .border_color(rgb(0x5a4739))
                .shadow(vec![BoxShadow {
                    inset: false,
                    color: rgba(0x0000008c).into(),
                    offset: gpui::point(px(0.), px(12.)),
                    // GPUI takes the Gaussian sigma, half the CSS blur radius.
                    blur_radius: px(17.),
                    spread_radius: px(0.),
                }])
                .child(mascot)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(units(13.05))
                        .line_height(units(17.62))
                        .line_clamp(3)
                        .child(n.text.clone()),
                )
                .child(
                    div()
                        .id(("close-toast", id))
                        .debug_selector(move || format!("close-toast-{id}"))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_none()
                        .size(units(26.))
                        .rounded(units(7.))
                        .cursor_pointer()
                        .hover(|b| b.bg(rgb(THIRD)))
                        .child(illustrations::icon("x", 0x817f7f, 14. * scale))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.notices.dismiss(id);
                            cx.stop_propagation();
                            cx.notify()
                        })),
                );
            host = host.child(line);
        }
        if moving {
            window.request_animation_frame()
        }
        Some(host)
    }
}

impl Point {
    pub fn toast_host(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        self.notices.view(
            window,
            cx,
            self.settings.animations == library::Animations::Snappy,
        )
    }
    pub fn success(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.notices.push(Kind::Success, self.status.clone().into())
    }
    pub fn warn(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.notices.push(Kind::Warning, self.status.clone().into())
    }
    pub fn problem(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.notices.push(Kind::Error, self.status.clone().into())
    }
    pub fn completed(&mut self, result: anyhow::Result<String>) {
        match result {
            Ok(text) => self.success(text),
            Err(e) => self.problem(format!("{e:#}")),
        }
    }
}
