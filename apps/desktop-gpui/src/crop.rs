//! Crop coordinates refer to the prepared source, before it is fitted to the device.
use super::*;
use library::CropRect;

fn drag_edge(crop: CropRect, edge: usize, start: f32, delta: f32) -> CropRect {
    let mut edges = crop.as_array();
    let direction = if edge < 2 { 1. } else { -1. };
    edges[edge] = (start + direction * delta).clamp(0., (0.99 - edges[(edge + 2) % 4]).max(0.));
    let [left, top, right, bottom] = edges;
    CropRect {
        left,
        top,
        right,
        bottom,
    }
}
impl Point {
    pub fn crop_editor(
        &self,
        image: Arc<Image>,
        ratio: f32,
        available: f32,
        cx: &Context<Self>,
    ) -> Div {
        let width = available;
        let height = width / ratio;
        let [l, t, r, b] = self.crop.as_array();
        let mut editor = div()
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .child(img(image).size_full())
            .children(
                [
                    (0., 0., l, 1.),
                    (1. - r, 0., r, 1.),
                    (l, 0., 1. - l - r, t),
                    (l, 1. - b, 1. - l - r, b),
                ]
                .into_iter()
                .filter(|(_, _, w, h)| *w > 0. && *h > 0.)
                .map(|(x, y, w, h)| {
                    div()
                        .absolute()
                        .left(px(x * width))
                        .top(px(y * height))
                        .w(px(w * width))
                        .h(px(h * height))
                        .bg(rgba(0x00000077))
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(l * width))
                    .right(px(r * width))
                    .top(px(t * height))
                    .bottom(px(b * height))
                    .border_2()
                    .border_color(rgb(0xffcc75)),
            )
            .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left)
                    && let Some((edge, start, value)) = s.drag
                {
                    let delta = if edge % 2 == 0 {
                        (f32::from(e.position.x) - start) / width
                    } else {
                        (f32::from(e.position.y) - start) / height
                    };
                    s.crop = drag_edge(s.crop, edge, value, delta);
                    s.preview = None;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if s.drag.take().is_some() {
                        s.refresh_crop();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if s.drag.take().is_some() {
                        s.refresh_crop();
                        cx.notify();
                    }
                }),
            );
        for (i, fraction) in [l, t, 1. - r, 1. - b].into_iter().enumerate() {
            let edge = div()
                .absolute()
                .cursor_pointer()
                .bg(rgba(0xffcc7555))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, _, _| {
                        let start = if i % 2 == 0 {
                            e.position.x
                        } else {
                            e.position.y
                        };
                        s.drag = Some((i, f32::from(start), s.crop.as_array()[i]));
                    }),
                );
            editor = editor.child(if i % 2 == 0 {
                edge.top_0()
                    .h_full()
                    .w(px(10.))
                    .left(px((width - 10.) * fraction))
            } else {
                edge.left_0()
                    .w_full()
                    .h(px(10.))
                    .top(px((height - 10.) * fraction))
            });
        }
        editor
    }
}
#[cfg(test)]
mod tests {
    use super::{CropRect, drag_edge};
    #[test]
    fn drag_preserves_opposite_edge_and_nonempty_area() {
        let rect = drag_edge(CropRect::default(), 0, 0., 0.25);
        let rect = drag_edge(rect, 2, 0., -0.9);
        assert_eq!(rect.left, 0.25);
        assert!((rect.right - 0.74).abs() < 0.001);
        assert_eq!(drag_edge(rect, 3, 0., 0.1).bottom, 0.);
    }
}
