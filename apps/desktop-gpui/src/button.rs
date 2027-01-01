//! Interaction paint for the native counterpart of .btn. The control keeps
//! its original layout, id, hit target and keyboard semantics during a press.
use super::*;
use scene::{DARK, INK, THIRD, ease};
use std::{cell::Cell, rc::Rc};

type Activation = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    inner: Stateful<Div>,
    point: WeakEntity<Point>,
    activate: Option<Activation>,
    hover_background: Option<u32>,
}

impl Button {
    pub fn with_window(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        if self.activate.is_some() {
            self.activate = Some(Box::new(f));
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        if disabled {
            self.activate = None;
            self.inner = self.inner.opacity(0.45).cursor_default();
        }
        self
    }

    pub fn hover_background(mut self, color: u32) -> Self {
        self.hover_background = Some(color);
        self
    }
}

pub fn button(
    cx: &Context<Point>,
    text: impl Into<SharedString>,
    primary: bool,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Button {
    let text = text.into();
    button_base(cx, text.clone(), primary, click).child(text)
}

pub fn button_base(
    cx: &Context<Point>,
    id: impl Into<SharedString>,
    primary: bool,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Button {
    let inner = div()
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
        .bg(rgb(if primary { INK } else { THIRD }))
        .text_color(rgb(if primary { DARK } else { INK }));
    let activate: Activation = Box::new(cx.listener(move |s, _, _, cx| {
        click(s, cx);
        cx.notify()
    }));
    Button {
        inner,
        point: cx.weak_entity(),
        activate: Some(activate),
        hover_background: primary.then_some(0xbfa395),
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}
impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}
impl StatefulInteractiveElement for Button {}
impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(elements)
    }
}

#[derive(Clone, Copy, Default)]
struct Pointer {
    over: bool,
    down: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Paint {
    background: Hsla,
    foreground: Hsla,
    opacity: f32,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn tint(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let alpha = lerp(a.a, b.a, t);
    if alpha <= 0. {
        return transparent_black();
    }
    let channel = |x, y| lerp(x * a.a, y * b.a, t) / alpha;
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: alpha,
    }
    .into()
}

impl Paint {
    fn between(a: Self, b: Self, t: f32) -> Self {
        Self {
            background: tint(a.background, b.background, t),
            foreground: tint(a.foreground, b.foreground, t),
            opacity: lerp(a.opacity, b.opacity, t),
        }
    }
}

struct Transition<T> {
    from: T,
    to: T,
    start: Instant,
}
impl<T: Copy + PartialEq> Transition<T> {
    fn still(value: T, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
        }
    }

    fn sample(&mut self, target: T, now: Instant, seconds: f32, mix: fn(T, T, f32) -> T) -> T {
        if self.from == self.to && self.to == target {
            return target;
        }
        let t = now.duration_since(self.start).as_secs_f32() / seconds;
        let current = if t >= 1. || self.from == self.to {
            self.from = self.to;
            self.to
        } else {
            mix(self.from, self.to, ease(t, [0.25, 0.1, 0.25, 1.]))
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

struct State {
    pointer: Rc<Cell<Pointer>>,
    paint: Transition<Paint>,
    press: Transition<f32>,
}

impl RenderOnce for Button {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.inner.interactivity().element_id.clone().unwrap();
        let now = cx.background_executor().now();
        let clean = self
            .point
            .upgrade()
            .is_some_and(|point| point.read(cx).settings.animations == library::Animations::Clean);
        let style = self.inner.style();
        let base = Paint {
            background: style
                .background
                .as_ref()
                .and_then(Fill::color)
                .and_then(|c| c.as_solid())
                .unwrap_or_default(),
            foreground: style.text.color.unwrap_or_default(),
            opacity: style.opacity.unwrap_or(1.),
        };
        let enabled = self.activate.is_some();
        let (pointer, paint, y) = window.with_global_id(id, |id, window| {
            window.with_element_state(id, |old: Option<State>, window| {
                let mut state = old.unwrap_or_else(|| State {
                    pointer: Rc::default(),
                    paint: Transition::still(base, now),
                    press: Transition::still(0., now),
                });
                let pointer = state.pointer.get();
                let mut target = base;
                if enabled && pointer.over {
                    let ghost = base.background.a == 0.;
                    target.background =
                        rgb(self
                            .hover_background
                            .unwrap_or(if ghost { THIRD } else { 0x52413a }))
                        .into();
                    if ghost && base.foreground == Hsla::from(rgb(0x817f7f)) {
                        target.foreground = rgb(INK).into();
                    }
                }
                let down = f32::from(enabled && pointer.down && pointer.over);
                let paint = state.paint.sample(
                    target,
                    now,
                    if clean { 0.18 } else { 0.05 },
                    Paint::between,
                );
                let y = state
                    .press
                    .sample(down, now, if clean { 0.12 } else { 0.05 }, lerp);
                if paint != target || y != down {
                    window.request_animation_frame();
                }
                ((state.pointer.clone(), paint, y), state)
            })
        });
        let over = pointer.clone();
        let down = pointer.clone();
        let up = pointer.clone();
        let mut element = self.inner.bg(paint.background).text_color(paint.foreground);
        if paint.opacity < 1. {
            element = element.opacity(paint.opacity);
        }
        if y > 0. {
            // The inset may already position an icon on top of a poster.
            let inset = &element.style().inset;
            let absolute = |value| match value {
                Some(Length::Definite(DefiniteLength::Absolute(value))) => {
                    Some(value.to_pixels(window.rem_size()))
                }
                _ => None,
            };
            if let Some(top) = absolute(inset.top) {
                element = element.top(top + px(y));
            } else if let Some(bottom) = absolute(inset.bottom) {
                element = element.bottom(bottom - px(y));
            } else {
                element = element.top(px(y));
            }
        }
        let Some(activate) = self.activate else {
            pointer.set(Pointer::default());
            return element;
        };
        element
            .on_click(activate)
            .on_hover(move |v, window, _| {
                over.set(Pointer {
                    over: *v,
                    ..over.get()
                });
                window.refresh();
            })
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                down.set(Pointer {
                    over: true,
                    down: enabled,
                });
                window.refresh();
            })
            .on_mouse_up(MouseButton::Left, move |_, window, _| {
                if up.get().down {
                    up.set(Pointer {
                        down: false,
                        ..up.get()
                    });
                    window.refresh();
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_, window, _| {
                if pointer.get().down {
                    pointer.set(Pointer::default());
                    window.refresh();
                }
            })
    }
}
