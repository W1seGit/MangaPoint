//! The native surface for confirmations and forms. The scrim and the panel
//! have different easing curves. Neither schedules a frame once settled.
use super::*;
use gpui_component::FocusTrapElement;
use scene::*;
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// Retain a scope for each visible dialog. The quit prompt may sit above
/// a second dialog. Closing only the top returns to the exact control below.
#[derive(Default)]
pub struct FocusLayers {
    scopes: RefCell<Vec<FocusHandle>>,
    visible: Cell<usize>,
    previous: Vec<Option<FocusHandle>>,
}

impl FocusLayers {
    pub fn begin(&mut self) {
        self.visible.set(0);
    }

    pub fn active(&self) -> bool {
        self.visible.get() > 0
    }

    pub fn mount(&self, cx: &App) -> (usize, FocusHandle) {
        let i = self.visible.get();
        self.visible.set(i + 1);
        let mut scopes = self.scopes.borrow_mut();
        if i == scopes.len() {
            scopes.push(cx.focus_handle());
        }
        (i, scopes[i].clone())
    }

    pub fn sync(&mut self, window: &mut Window, cx: &mut App) {
        let count = self.visible.get();
        let scopes = self.scopes.get_mut();
        let old = self.previous.len();
        if count < old {
            // A confirmed navigation may have focused a new page already.
            // Restore only if focus was still held by a closing dialog.
            let restore = self.previous[count].take();
            self.previous.truncate(count);
            if window.focused(cx).is_none_or(|focus| {
                scopes[count..]
                    .iter()
                    .any(|scope| scope.contains(&focus, window))
            }) && let Some(handle) = restore.filter(|h| h.is_rendered(window))
            {
                handle.focus(window, cx);
            }
            scopes.truncate(count);
        }
        for i in old..count {
            let focus = if i == old {
                window.focused(cx)
            } else {
                Some(scopes[i - 1].clone())
            };
            self.previous.push(focus);
        }
        if let Some(top) = scopes.last()
            && !top.contains_focused(window, cx)
        {
            // Children receive their focus handles during layout. Keep a
            // field's explicit autofocus if its dialog just opened.
            let top = top.clone();
            window.defer(cx, move |window, cx| {
                if top.is_rendered(window) && !top.contains_focused(window, cx) {
                    top.focus(window, cx);
                }
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Normal,
    Primary,
    Danger,
}

pub fn modal_button(
    cx: &Context<Point>,
    selector: &'static str,
    text: &'static str,
    tone: Tone,
    click: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Button {
    let primary = tone == Tone::Primary;
    button_base(cx, selector, primary, click)
        .debug_selector(move || selector.into())
        .h(px(38.))
        .px(px(18.))
        .gap(px(8.))
        .text_size(px(13.775))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .when(tone == Tone::Danger, |b| b.text_color(rgb(0xf08585)))
        .child(text)
}

pub fn modal_title(title: impl Into<SharedString>) -> Div {
    label(title)
        .text_size(px(20.3))
        .line_height(px(25.))
        .mb(px(10.))
}

pub fn modal_actions() -> Div {
    row().justify_end().gap(px(10.)).mt(px(18.)).flex_wrap()
}

impl Point {
    pub fn confirmation(
        &self,
        cx: &App,
        title: impl Into<SharedString>,
        note: impl Into<SharedString>,
        actions: Div,
    ) -> Div {
        self.modal(
            cx,
            460.,
            col()
                .gap_0()
                .child(modal_title(title))
                .child(
                    div()
                        .line_height(px(21.))
                        // GPUI counts a trailing space when wrapping. Let that
                        // space hang into the padding, as on the original panels.
                        .mr(px(-5.))
                        .child(note.into()),
                )
                .child(actions),
        )
    }

    pub fn modal(&self, cx: &App, width: f32, body: Div) -> Div {
        self.modal_with_exit(cx, width, body, None)
    }

    pub fn modal_with_exit(&self, cx: &App, width: f32, body: Div, exit: Option<f32>) -> Div {
        self.modal_surface(cx, width, body, exit, div().id("modal-backdrop"))
    }

    pub fn modal_surface(
        &self,
        cx: &App,
        width: f32,
        body: Div,
        exit: Option<f32>,
        scrim: Stateful<Div>,
    ) -> Div {
        let (index, scope) = self.dialogs.mount(cx);
        div().absolute().inset_0().child(
            self.modal_body(width, body, exit, scrim)
                .tab_group()
                .focus_trap(("dialog", index), &scope)
                .role(Role::Dialog),
        )
    }

    fn modal_body(&self, width: f32, body: Div, exit: Option<f32>, scrim: Stateful<Div>) -> Div {
        let scrim = scrim.absolute().inset_0().bg(rgba(0x161210c7));
        let panel = body
            .relative()
            .debug_selector(|| "modal-panel".into())
            .occlude()
            .w(px(width))
            .max_w_full()
            .p(px(24.))
            .rounded(px(25.))
            .bg(rgb(SUB));
        let host = div()
            .key_context("Modal")
            .absolute()
            .inset_0()
            .occlude()
            .p(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .font_family("Inter")
            .text_size(px(14.5))
            .text_color(rgb(INK));
        if self.settings.animations != library::Animations::Clean {
            return host.child(scrim).child(panel);
        }
        if let Some(progress) = exit {
            let t = ease(progress, [0.42, 0., 1., 1.]);
            return host.child(scrim.opacity(1. - t)).child(
                panel
                    .opacity(1. - t)
                    .top(px(14. * t))
                    .w(px(width * (1. - 0.02 * t)))
                    .px(px(24. - width * 0.01 * t))
                    .py(px(24. * (1. - 0.02 * t))),
            );
        }
        host.child(scrim.with_animation(
            "modal-fade",
            Animation::new(Duration::from_millis(200)).with_easing(|t| ease(t, [0., 0., 0.58, 1.])),
            |el, t| el.opacity(t),
        ))
        .child(
            panel.with_animation(
                "modal-pop",
                Animation::new(Duration::from_millis(260))
                    .with_easing(|t| ease(t, [0.2, 0.9, 0.3, 1.])),
                move |el, t| {
                    let scale = 0.97 + 0.03 * t;
                    // Keep the line box width stable as the outer padding expands.
                    el.opacity(t)
                        .top(px(22. * (1. - t)))
                        .w(px(width * scale))
                        .px(px(24. - width * (1. - scale) * 0.5))
                        .py(px(24. * scale))
                },
            ),
        )
    }
}
