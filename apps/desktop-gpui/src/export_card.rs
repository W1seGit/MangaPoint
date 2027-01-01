//! Reader and preset choices share the same layout and easing. Keep each
//! hover local to its stable element ID, including the two nested actions.
use super::send_panel::{LINE, MUTED};
use super::*;

fn fade(key: &'static str, on: bool, seconds: f32, window: &mut Window, cx: &App) -> f32 {
    animate_value(
        key,
        f32::from(on),
        seconds,
        [0.25, 0.1, 0.25, 1.],
        window,
        cx,
    )
}

#[derive(IntoElement)]
pub(super) struct Card {
    pub body: Stateful<Div>,
    pub head: Div,
    pub description: Option<Div>,
    pub active: bool,
    pub last: bool,
    pub actions: Vec<(u32, Stateful<Div>)>,
}

impl RenderOnce for Card {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.body.interactivity().element_id.clone().unwrap();
        window.with_id(id, |window| {
            let (body, over) = track(self.body, window, cx);
            let highlight = self.active || over;
            let fill = fade("fill", highlight, 0.18, window, cx);
            let edge = fade("edge", self.active, 0.18, window, cx);
            let mut head = self.head;
            if !self.actions.is_empty() {
                let alpha = fade("actions", highlight, 0.15, window, cx);
                let mut actions = row().gap(px(2.)).flex_none();
                for (color, mut item) in self.actions {
                    let id = item.interactivity().element_id.clone().unwrap();
                    actions = actions.child(window.with_id(id, |window| {
                        let (item, hover) = track(item, window, cx);
                        let t = fade("icon", hover, 0.15, window, cx);
                        item.opacity(alpha)
                            .focus_visible(|e| button::focus_outline(e).opacity(1.))
                            .bg(Hsla::from(rgb(THIRD)).opacity(t))
                            .text_color(mix_color(MUTED, color, t))
                    }));
                }
                head = head.child(actions);
            }
            let (base, lit) = if self.last { (SUB, THIRD) } else { (DARK, SUB) };
            body.gap_0()
                .flex_none()
                .cursor_pointer()
                .rounded(px(10.))
                .border_1()
                .border_color(mix_color(THIRD, INK, edge))
                .bg(mix_color(base, lit, fill))
                .px(px(12.))
                .py(px(9.))
                .child(head.when(self.active, |e| {
                    e.child(illustrations::icon("check", INK, 14.).flex_none())
                }))
                .children(self.description)
        })
    }
}

fn track(item: Stateful<Div>, window: &mut Window, cx: &mut App) -> (Stateful<Div>, bool) {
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

#[derive(IntoElement)]
pub(super) struct Add(pub Stateful<Div>);

impl RenderOnce for Add {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.0.interactivity().element_id.clone().unwrap();
        window.with_id(id, |window| {
            let (item, hover) = track(self.0, window, cx);
            let t = fade("fill", hover, 0.18, window, cx);
            item.bg(mix_color(DARK, SUB, t))
                .child(outline(mix_color(LINE, MUTED, t)))
                .text_color(mix_color(MUTED, INK, t))
        })
    }
}

// The stock GPUI dash is 2px with a 1px gap. Retain a native 3/3
// path over hover frames, rebuilding only after a layout change.
fn outline(color: Rgba) -> impl IntoElement {
    canvas(
        |bounds, window, _| {
            window.with_global_id("outline".into(), |id, window| {
                window.with_element_state(
                    id,
                    |old: Option<(Bounds<Pixels>, Option<gpui::Path>)>, _| {
                        let path = match old {
                            Some((previous, path)) if bounds == previous => path,
                            _ => dashed_rect(bounds),
                        };
                        (path.clone(), (bounds, path))
                    },
                )
            })
        },
        move |_, path, window, _| {
            if let Some(path) = path {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .inset_0()
}

fn dashed_rect(bounds: Bounds<Pixels>) -> Option<gpui::Path> {
    let b = bounds.inset(px(0.5));
    if b.size.width <= px(0.) || b.size.height <= px(0.) {
        return None;
    }
    let r = px(9.5).min(b.size.width / 2.).min(b.size.height / 2.);
    let mut path = PathBuilder::stroke(px(1.)).dash_array(&[px(3.), px(3.)]);
    let corners = [
        (point(b.right() - r, b.top()), point(b.right(), b.top() + r)),
        (
            point(b.right(), b.bottom() - r),
            point(b.right() - r, b.bottom()),
        ),
        (
            point(b.left() + r, b.bottom()),
            point(b.left(), b.bottom() - r),
        ),
        (point(b.left(), b.top() + r), point(b.left() + r, b.top())),
    ];
    path.move_to(corners[3].1);
    for (start, end) in corners {
        path.line_to(start);
        path.arc_to(point(r, r), px(0.), false, true, end);
    }
    path.close();
    path.build().ok()
}

pub(super) fn new_button(
    cx: &Context<Point>,
    id: &'static str,
    title: &'static str,
    action: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .button_role(title)
        .debug_selector(move || id.into())
        .flex_none()
        .h(px(37.))
        .w_full()
        .gap(px(8.))
        .justify_center()
        .cursor_pointer()
        .rounded(px(10.))
        .relative()
        .child(button_icon("plus", 14.))
        .child(title)
        .on_click(cx.listener(move |s, _, _, cx| {
            action(s, cx);
            cx.notify()
        }))
}
