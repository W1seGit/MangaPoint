//! Crop interaction is local until Apply. Record the size of the actual
//! image at pointer down so handles, zoom and letterboxing agree.
use super::*;
use library::CropRect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    Move,
}
use Handle::*;
impl Handle {
    fn cursor(self) -> CursorStyle {
        match self {
            NW | SE => CursorStyle::ResizeUpLeftDownRight,
            NE | SW => CursorStyle::ResizeUpRightDownLeft,
            N | S => CursorStyle::ResizeUpDown,
            E | W => CursorStyle::ResizeLeftRight,
            Move => CursorStyle::OpenHand,
        }
    }
    fn apply(self, crop: CropRect, dx: f32, dy: f32) -> CropRect {
        let [mut l, mut t, mut r, mut b] = crop.as_array();
        if self == Move {
            let x = dx.clamp(-l, r);
            let y = dy.clamp(-t, b);
            l += x;
            r -= x;
            t += y;
            b -= y;
        } else {
            if matches!(self, W | NW | SW) {
                l = (l + dx).clamp(0., (0.99 - r).max(0.))
            }
            if matches!(self, N | NW | NE) {
                t = (t + dy).clamp(0., (0.99 - b).max(0.))
            }
            if matches!(self, E | NE | SE) {
                r = (r - dx).clamp(0., (0.99 - l).max(0.))
            }
            if matches!(self, S | SE | SW) {
                b = (b - dy).clamp(0., (0.99 - t).max(0.))
            }
        }
        CropRect {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
        .normalized()
    }
}
#[derive(Clone, Copy)]
pub(super) struct Drag {
    handle: Handle,
    initial: CropRect,
    start: gpui::Point<Pixels>,
    size: Size<Pixels>,
}
impl Point {
    fn begin_crop(&self, handle: Handle, size: Size<Pixels>, cx: &Context<Self>) -> Div {
        div().absolute().cursor(handle.cursor()).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &MouseDownEvent, window, cx| {
                s.drag = Some(Drag {
                    handle,
                    initial: s.crop,
                    start: e.position,
                    size,
                });
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }
    pub fn crop_editor(
        &self,
        image: Arc<RenderImage>,
        ratio: f32,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let outer_width = width;
        let outer_height = width / ratio;
        let width = (outer_width - 2.).max(1.);
        let height = (outer_height - 2.).max(1.);
        let size = gpui::size(px(width), px(height));
        let [l, t, r, b] = self.crop.as_array();
        let x = l * width;
        let y = t * height;
        let w = (1. - l - r) * width;
        let h = (1. - t - b) * height;
        let mut editor = div()
            .relative()
            .flex_none()
            .w(px(outer_width))
            .h(px(outer_height))
            .border_1()
            .border_color(rgb(scene::INK))
            .overflow_hidden()
            .child(img(image).size_full())
            .children(
                [
                    (0., 0., width, y),
                    (0., y + h, width, b * height),
                    (0., y, x, h),
                    (x + w, y, r * width, h),
                ]
                .into_iter()
                .filter(|(_, _, w, h)| *w > 0. && *h > 0.)
                .map(|(x, y, w, h)| {
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .bg(rgba(0x0000009e))
                }),
            )
            .child(
                self.begin_crop(Move, size, cx)
                    .debug_selector(|| "crop-move".into())
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .border_1()
                    .border_color(rgb(scene::INK)),
            );
        for f in [0.33, 0.66] {
            editor = editor
                .child(
                    div()
                        .absolute()
                        .left(px(x + w * f))
                        .top(px(y))
                        .h(px(h))
                        .w(px(1.))
                        .bg(rgba(0xffffff70)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y + h * f))
                        .w(px(w))
                        .h(px(1.))
                        .bg(rgba(0xffffff70)),
                );
        }
        for (handle, fx, fy, id) in [
            (NW, 0., 0., "crop-nw"),
            (N, 0.5, 0., "crop-n"),
            (NE, 1., 0., "crop-ne"),
            (E, 1., 0.5, "crop-e"),
            (SE, 1., 1., "crop-se"),
            (S, 0.5, 1., "crop-s"),
            (SW, 0., 1., "crop-sw"),
            (W, 0., 0.5, "crop-w"),
        ] {
            editor = editor.child(
                self.begin_crop(handle, size, cx)
                    .debug_selector(move || id.into())
                    .left(px(x + 1. + (w - 2.) * fx - 5.5))
                    .top(px(y + 1. + (h - 2.) * fy - 5.5))
                    .size(px(11.))
                    .bg(white())
                    .border_1()
                    .border_color(black())
                    .rounded(px(2.)),
            );
        }
        editor
    }

    fn finish_crop_drag(&mut self) {
        if let Some(d) = self.drag.take()
            && d.initial != self.crop
        {
            self.refresh_crop();
        }
    }
    /// The overlay keeps receiving moves beyond the edges of the image,
    /// even after the cursor has left the little square being dragged.
    pub fn crop_drag_overlay(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let drag = self.drag?;
        Some(
            div()
                .id("crop-capture")
                .absolute()
                .inset_0()
                .occlude()
                .cursor(if drag.handle == Move {
                    CursorStyle::ClosedHand
                } else {
                    drag.handle.cursor()
                })
                .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                    if e.pressed_button == Some(MouseButton::Left) {
                        let delta = e.position - drag.start;
                        s.crop = drag.handle.apply(
                            drag.initial,
                            delta.x / drag.size.width,
                            delta.y / drag.size.height,
                        );
                    } else {
                        s.finish_crop_drag();
                    }
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.finish_crop_drag();
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.finish_crop_drag();
                        cx.notify();
                    }),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CropRect, E, Move, NW, S, SE, W};
    #[test]
    fn handles_keep_the_opposite_edge_and_moving_keeps_the_area() {
        let rect = W.apply(CropRect::default(), 0.25, 0.);
        let rect = E.apply(rect, -0.9, 0.);
        assert_eq!(rect.left, 0.25);
        assert!((rect.right - 0.74).abs() < 0.001);
        assert_eq!(S.apply(rect, 0., 0.1).bottom, 0.);
        let rect = SE.apply(NW.apply(Default::default(), 0.2, 0.1), -0.15, -0.25);
        let moved = Move.apply(rect, 4., -4.);
        assert_eq!(moved.top, 0.);
        assert_eq!(moved.right, 0.);
        assert!((moved.left - 0.35).abs() < 0.001 && (moved.bottom - 0.35).abs() < 0.001);
    }
}
