//! GPUI implementation of the desktop export panel sizing and drag rules.
use super::*;

const MIN_PANEL: f32 = 160.;
const HEAD: f32 = 40.;
pub const FOOTER: f32 = 184.;
pub const DOCK: f32 = 80.;

#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Layout {
    left: Option<f32>,
    right: Option<f32>,
    presets: Option<f32>,
    series: Option<f32>,
    send: Option<f32>,
}

impl Layout {
    pub(super) fn widths(self, w: f32) -> (f32, f32, f32) {
        if w < 1080. {
            return (w, w, w);
        }
        let (l, r) = if w <= 1500. {
            (290., 350.)
        } else {
            (340., 400.)
        };
        // Leave room for the editor after restoring a wide layout on a
        // smaller monitor. Keep the saved values for when the window grows.
        let left = self.left.unwrap_or(l).clamp(220., 620.);
        let right = self.right.unwrap_or(r).clamp(220., 620.);
        let excess = (left + right + 360. - w).max(0.);
        let fraction = (left - 220.) / (left + right - 440.).max(1.);
        (
            left - excess * fraction,
            w - left - right + excess,
            right - excess * (1. - fraction),
        )
    }
    fn heights(self, h: f32, closed: [bool; 5], original: bool) -> [f32; 5] {
        let [presets, edit, series, chapters, send] = closed;
        // Values below are body heights. A collapsed panel keeps its 40px bar.
        let left = (h - 3. * HEAD).max(0.);
        let mut p = if presets {
            0.
        } else {
            self.presets.unwrap_or(279.).max(MIN_PANEL) - HEAD
        };
        let mut s = if series {
            0.
        } else {
            self.series.unwrap_or(MIN_PANEL).max(MIN_PANEL) - HEAD
        };
        let budget = (left - if edit { 0. } else { MIN_PANEL - HEAD }).max(0.);
        if p + s > budget {
            let min = (MIN_PANEL - HEAD).min(budget / 2.);
            if p == 0. {
                s = budget;
            } else if s == 0. {
                p = budget;
            } else {
                p = (budget * p / (p + s)).clamp(min, budget - min);
                s = budget - p;
            }
        }
        if edit && !series {
            s = left - p;
        }
        if original {
            p = 0.;
            s = if series { 0. } else { (h - HEAD).max(0.) };
        }
        let e = if edit || original {
            0.
        } else {
            (left - p - s).max(0.)
        };
        let right = (h - 2. * HEAD - FOOTER).max(0.);
        let max_send = (right - (MIN_PANEL - HEAD)).clamp(right * 0.5, right);
        let d = if send {
            0.
        } else if chapters {
            right
        } else {
            (self.send.unwrap_or(740.).max(MIN_PANEL) - HEAD).min(max_send)
        };
        let c = if chapters { 0. } else { right - d };
        [p, e, s, c, d]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Left,
    Right,
    Presets,
    Series,
    Send,
}
impl Edge {
    fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
    fn cursor(self) -> CursorStyle {
        if self.vertical() {
            CursorStyle::ResizeColumn
        } else {
            CursorStyle::ResizeRow
        }
    }
}

/// Keep the seven-pixel target fixed while its center line animates.
/// During a drag the capture overlay owns the pointer, so the line must
/// also follow the active edge when the handle is no longer hovered.
#[derive(IntoElement)]
struct Grip {
    key: &'static str,
    edge: Edge,
    held: bool,
}
impl RenderOnce for Grip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let over = window.use_state(cx, |_, _| false);
        let t = animate_value(
            "highlight",
            f32::from(self.held || *over.read(cx)),
            0.12,
            [0.25, 0.1, 0.25, 1.],
            window,
            cx,
        );
        let line = div()
            .absolute()
            .debug_selector(move || format!("{}-line", self.key));
        let line = if self.edge.vertical() {
            // Only the innermost pixel of the highlight falls inside
            // the column. Leave the pane border and the preview alone.
            line.h_full()
                .w(px(1.))
                .left(px(if self.edge == Edge::Left { 2. } else { 4. }))
                .bg(rgb(INK))
                .opacity(t)
        } else {
            line.w_full()
                .h(px(1. + 2. * t))
                .top(px(3. - t))
                .bg(mix_color(THIRD, INK, t))
        };
        div()
            .id("grip")
            .size_full()
            .on_hover(move |value, _, cx| {
                over.update(cx, |old, cx| {
                    if *old != *value {
                        *old = *value;
                        cx.notify();
                    }
                })
            })
            .child(line)
    }
}

struct Drag {
    edge: Edge,
    start: gpui::Point<Pixels>,
    value: f32,
    max: f32,
}

#[derive(Default)]
pub(super) struct Split {
    pub(super) layout: Layout,
    pub(super) heights: [f32; 5],
    animation: Option<(Instant, [f32; 5])>,
    drag: Option<Drag>,
}
impl Point {
    pub(super) fn toggle_panel(&mut self, i: usize) {
        if self.settings.animations == library::Animations::Clean {
            self.ui.split.animation = Some((Instant::now(), self.ui.split.heights));
        }
        self.plan.folded[i] ^= true;
    }
    pub fn sync_panels(&mut self, w: f32, h: f32, window: &mut Window) {
        let split = &mut self.ui.split;
        let target = split.layout.heights(
            h - DOCK - if w < 1080. { 50. } else { 0. },
            self.plan.folded,
            device_profiles::is_original(&self.settings.device),
        );
        split.heights = target;
        if let Some((at, from)) = split.animation {
            let t = at.elapsed().as_secs_f32() / 0.28;
            if t < 1. {
                let progress = scene::ease(t, [0.25, 0.1, 0.25, 1.]);
                for (v, old) in split.heights.iter_mut().zip(from) {
                    *v = old + (*v - old) * progress;
                }
                window.request_animation_frame();
            } else {
                split.animation = None;
            }
        }
    }
    pub fn restore_layout(&mut self, layout: Layout) {
        self.ui.split.layout = layout;
    }
    pub fn end_resize(&mut self) {
        if self.ui.split.drag.take().is_some() {
            let _ = self
                .tx
                .try_send((Command::SaveLayout(self.ui.split.layout), CancelFlag::new()));
        }
    }
    pub(super) fn dividers(&self, w: f32, h: f32, cx: &Context<Self>) -> Vec<AnyElement> {
        use Edge::*;
        let split = &self.ui.split;
        let mut out = Vec::with_capacity(5);
        let overlay = split.drag.as_ref().map(|drag| {
            div()
                .id("resize-export")
                .absolute()
                .inset_0()
                .occlude()
                .cursor(drag.edge.cursor())
                .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                    if e.pressed_button != Some(MouseButton::Left) {
                        s.end_resize();
                        cx.notify();
                        return;
                    }
                    let split = &mut s.ui.split;
                    let Some(d) = &split.drag else { return };
                    let delta = e.position - d.start;
                    let set = |change: Pixels| {
                        Some(
                            (d.value + f32::from(change))
                                .round()
                                .clamp(if d.edge.vertical() { 220. } else { MIN_PANEL }, d.max),
                        )
                    };
                    match d.edge {
                        Left => split.layout.left = set(delta.x),
                        Right => split.layout.right = set(-delta.x),
                        Presets => split.layout.presets = set(delta.y),
                        Series => split.layout.series = set(-delta.y),
                        Send => split.layout.send = set(-delta.y),
                    }
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.end_resize();
                        cx.notify()
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.end_resize();
                        cx.notify()
                    }),
                )
                .into_any_element()
        });
        let narrow = w < 1080.;
        let (left, _, right) = split.layout.widths(w);
        let mut add = |key: &'static str,
                       edge: Edge,
                       x: f32,
                       y: f32,
                       width: f32,
                       height: f32,
                       value: f32,
                       max: f32| {
            out.push(
                div()
                    .id(key)
                    .tooltip(tip(if edge.vertical() {
                        "Drag to make this column wider or narrower"
                    } else {
                        "Drag to resize the panels"
                    }))
                    .debug_selector(move || key.into())
                    .absolute()
                    .occlude()
                    .left(px(x))
                    .top(px(y))
                    .w(px(width))
                    .h(px(height))
                    .cursor(edge.cursor())
                    .child(Grip {
                        key,
                        edge,
                        held: split.drag.as_ref().is_some_and(|d| d.edge == edge),
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            s.ui.split.drag = Some(Drag {
                                edge,
                                start: e.position,
                                value,
                                max: max.max(value),
                            });
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
        };
        let top = if narrow { 50. } else { 0. };
        let bottom = h - DOCK;
        if !narrow {
            add(
                "split-left",
                Left,
                left - 4.,
                0.,
                7.,
                bottom,
                left,
                620f32.min(w - right - 360.),
            );
            add(
                "split-right",
                Right,
                w - right - 3.,
                0.,
                7.,
                bottom,
                right,
                620f32.min(w - left - 360.),
            );
        }
        let [p, e, s, c, d] = split.heights.map(|v| v + HEAD);
        if (!narrow || self.ui.tab == 1) && !device_profiles::is_original(&self.settings.device) {
            if !self.plan.folded[0] {
                add(
                    "split-presets",
                    Presets,
                    0.,
                    top + p - 3.,
                    left,
                    7.,
                    p,
                    p + e - MIN_PANEL,
                );
            }
            if !self.plan.folded[2] && !self.plan.folded[1] {
                add(
                    "split-series",
                    Series,
                    0.,
                    bottom - s - 3.,
                    left,
                    7.,
                    s,
                    s + e - MIN_PANEL,
                );
            }
        }
        if (!narrow || self.ui.tab == 2) && !self.plan.folded[3] && !self.plan.folded[4] {
            add(
                "split-send",
                Send,
                w - right,
                top + c - 4.,
                right,
                7.,
                d,
                d + c - MIN_PANEL,
            );
        }
        out.extend(overlay);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{FOOTER, HEAD, Layout};
    #[test]
    fn restore_respects_a_smaller_window_and_keeps_the_larger_layout() {
        let layout = Layout {
            left: Some(600.),
            right: Some(520.),
            series: Some(410.),
            presets: Some(540.),
            ..Default::default()
        };
        let (l, m, r) = layout.widths(1080.);
        assert!(l >= 220. && r >= 220. && m >= 359.99);
        assert_eq!(layout.widths(1800.), (600., 680., 520.));
        let [p, e, s, c, d] = layout.heights(637., [false; 5], false);
        assert!(p.min(e).min(s).min(c).min(d) >= 119.99);
        assert!((p + e + s + 3. * HEAD - 637.).abs() < 0.01);
        assert!((c + d + 2. * HEAD + FOOTER - 637.).abs() < 0.01);
    }
}
