//! Interaction paint for the native counterpart of .btn. The control keeps
//! its original layout, id, hit target and keyboard semantics during a press.
use super::*;
use scene::{DARK, INK, LIGHT, THIRD, Transition, lerp};
use std::{cell::Cell, rc::Rc};

const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.];
const NAV_EASE: [f32; 4] = [0.34, 1.5, 0.64, 1.];

/// These are distinct controls in the original desktop theme. Selection
/// changes tint, hover motion and which transform applies during a press.
#[derive(Clone, Copy)]
pub enum Effect {
    Button,
    Pill(bool),
    Navigation(bool),
    Segment(bool),
    Compare(bool),
    Poster,
    Save { saved: bool },
}

impl Effect {
    fn scales(self) -> bool {
        matches!(
            self,
            Self::Segment(_) | Self::Navigation(true) | Self::Poster | Self::Save { .. }
        )
    }

    fn timing(self, clean: bool) -> (f32, f32, [f32; 4]) {
        let (color, movement, curve) = match self {
            Self::Compare(_) => return (0.18, 0.18, EASE),
            Self::Segment(_) => return (0.2, 0.15, EASE),
            Self::Poster | Self::Save { .. } => return (0.18, 0.18, [0.34, 1.6, 0.64, 1.]),
            Self::Navigation(_) => (0.22, 0.22, NAV_EASE),
            _ => (0.18, 0.12, EASE),
        };
        if clean {
            (color, movement, curve)
        } else {
            (0.05, 0.05, curve)
        }
    }

    fn movement(self, pointer: Pointer) -> f32 {
        if !pointer.over {
            return 0.;
        }
        match self {
            Self::Pill(_) => -1.,
            Self::Poster | Self::Save { .. } if !pointer.down => -1.,
            Self::Poster | Self::Navigation(false) | Self::Compare(_) => 0.,
            _ => f32::from(pointer.down),
        }
    }

    fn hovered(self, mut paint: Paint, color: Option<u32>) -> Paint {
        let ghost = paint.background.a == 0.;
        match self {
            Self::Segment(true) | Self::Pill(true) | Self::Navigation(true) => {}
            Self::Compare(true) => {}
            Self::Compare(false) => paint.foreground = rgb(INK).into(),
            Self::Navigation(false) => paint.foreground = rgb(LIGHT).into(),
            Self::Pill(false) if ghost => {}
            Self::Save { saved: true } => {}
            _ => {
                paint.background =
                    rgb(color.unwrap_or(if ghost { THIRD } else { 0x52413a })).into();
                if ghost && paint.foreground == Hsla::from(rgb(0x817f7f)) {
                    paint.foreground = rgb(INK).into();
                }
            }
        }
        paint
    }
}

type Activation = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    inner: Stateful<Div>,
    point: WeakEntity<Point>,
    activate: Option<Activation>,
    hover_background: Option<u32>,
    effect: Effect,
    contents: Vec<AnyElement>,
}

impl Button {
    pub fn effect(mut self, effect: Effect) -> Self {
        self.effect = effect;
        self
    }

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

    /// GPUI applies opacity to each draw primitive. Fading a label on
    /// top of an already faded fill lets that fill show through twice.
    /// Blend both against the panel so they fade together, as in .btn.
    pub fn disabled_on(mut self, disabled: bool, panel: u32) -> Self {
        if disabled {
            self.activate = None;
            self.inner = self.inner.cursor_default();
            let style = self.inner.style();
            let fade = |color: Hsla| rgb(panel).blend(color.opacity(0.45).to_rgb());
            if let Some(fill) = style
                .background
                .as_ref()
                .and_then(Fill::color)
                .and_then(|c| c.as_solid())
            {
                style.background = Some(fade(fill).into());
            }
            if let Some(color) = style.text.color {
                style.text.color = Some(fade(color).into());
            }
        }
        self
    }

    pub fn hover_background(mut self, color: u32) -> Self {
        self.hover_background = Some(color);
        self
    }
}

/// The standard two-pixel keyboard outline. It must not change the
/// box model or show during pointer navigation.
pub fn focus_outline(style: StyleRefinement) -> StyleRefinement {
    // An outer box shadow paints the entire rect, so only use it behind
    // opaque content. Inset shadows leave a hole for transparent rows.
    focus_ring(style, true)
}

pub fn filled_focus_outline(style: StyleRefinement) -> StyleRefinement {
    focus_ring(style, false)
}

fn focus_ring(style: StyleRefinement, inset: bool) -> StyleRefinement {
    style.shadow(vec![BoxShadow {
        color: rgb(0x3584e4).into(),
        spread_radius: px(2.),
        inset,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
    }])
}

/// Keyboard and accessibility behavior for controls whose contents
/// determine their own shape (cards, disclosure headings and checkboxes).
pub trait Control: StatefulInteractiveElement + Sized {
    fn button_role(self, label: impl Into<SharedString>) -> Self {
        self.role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .focus_visible(focus_outline)
    }

    fn checkbox_role(self, label: impl Into<SharedString>, checked: bool) -> Self {
        self.role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(checked.into())
            .tab_index(0)
            .focus_visible(focus_outline)
    }
}

impl Control for Stateful<Div> {}

/// GPUI's SVG element takes an explicit tint. Use the button's current
/// animated color so the icon brightens along with the hover background.
#[derive(IntoElement)]
pub struct ButtonIcon {
    name: &'static str,
    size: f32,
    selector: Option<String>,
}

impl RenderOnce for ButtonIcon {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        illustrations::icon(self.name, INK, self.size)
            .text_color(window.text_style().color)
            .when_some(self.selector, |icon, selector| {
                icon.debug_selector(move || format!("{selector}-glyph"))
            })
    }
}

pub fn button_icon(name: &'static str, size: f32) -> ButtonIcon {
    ButtonIcon {
        name,
        size,
        selector: None,
    }
}
impl ButtonIcon {
    pub fn named(mut self, selector: String) -> Self {
        self.selector = Some(selector);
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
        .role(Role::Button)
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
        effect: Effect::Button,
        contents: Vec::new(),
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
        if self.effect.scales() {
            self.contents.extend(elements);
        } else {
            self.inner.extend(elements)
        }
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

struct State {
    pointer: Rc<Cell<Pointer>>,
    paint: Transition<Paint>,
    movement: Transition<f32>,
    slide: Transition<f32>,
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
        let effect = self.effect;
        let (fade, duration, curve) = effect.timing(clean);
        let mut compare_edge = None;
        let (pointer, paint, offset, slide) = window.with_global_id(id, |id, window| {
            window.with_element_state(id, |old: Option<State>, window| {
                let mut state = old.unwrap_or_else(|| State {
                    pointer: Rc::default(),
                    paint: Transition::still(base, now),
                    movement: Transition::still(0., now),
                    slide: Transition::still(0., now),
                });
                let pointer = if enabled {
                    state.pointer.get()
                } else {
                    Pointer::default()
                };
                let target = if pointer.over {
                    effect.hovered(base, self.hover_background)
                } else {
                    base
                };
                if let Effect::Compare(on) = effect {
                    compare_edge = Some(scene::animate_value(
                        "edge",
                        f32::from(on || pointer.over),
                        fade,
                        EASE,
                        window,
                        cx,
                    ));
                }
                let movement = effect.movement(pointer);
                let paint = state.paint.sample(target, now, fade, EASE, Paint::between);
                let offset = state.movement.sample(movement, now, duration, curve, lerp);
                // Selection and press scale can change during a slide.
                let shift = match effect {
                    Effect::Navigation(false) if pointer.over => 5.,
                    // The original Read and Download buttons take the
                    // common active button's vertical nudge when held.
                    Effect::Poster if pointer.over && pointer.down => 1.,
                    _ => 0.,
                };
                let slide = state.slide.sample(shift, now, duration, curve, lerp);
                if paint != target || offset != movement || slide != shift {
                    window.request_animation_frame();
                }
                ((state.pointer.clone(), paint, offset, slide), state)
            })
        });
        let over = pointer.clone();
        let down = pointer.clone();
        let up = pointer.clone();
        let mut element = self.inner.bg(paint.background).text_color(paint.foreground);
        if let Some(edge) = compare_edge {
            element = element.border_color(scene::mix_color(0x5a4739, INK, edge));
        }
        if paint.opacity < 1. {
            element = element.opacity(paint.opacity);
        }
        if slide != 0. {
            element = if matches!(effect, Effect::Poster) {
                element.top(px(slide))
            } else {
                element.left(px(slide))
            };
        }
        if effect.scales() {
            // Keep the flex slot and input surface stationary. Scale the
            // fill around its center and shape the label at the new size.
            let saved = matches!(effect, Effect::Save { saved: true });
            if saved || offset != 0. || (matches!(effect, Effect::Poster) && slide != 0.) {
                let inset = 0.015 * offset;
                if let Some(font) = element.style().text.font_size {
                    element =
                        element.text_size(font.to_pixels(window.rem_size()) * (1. - inset * 2.));
                }
                element = element.bg(transparent_black()).child(
                    div()
                        .absolute()
                        .inset(relative(inset))
                        .rounded_full()
                        .when(
                            matches!(effect, Effect::Poster | Effect::Save { .. }),
                            |el| el.debug_selector(|| "card-action-fill".into()),
                        )
                        .when(saved, |el| el.border_2().border_color(rgb(INK)))
                        .bg(paint.background),
                );
            }
            element = element.children(self.contents);
        } else if offset != 0. {
            let y = offset;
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
            .tab_index(0)
            .focus_visible(|style| focus_ring(style, paint.background.a < 1.))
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
