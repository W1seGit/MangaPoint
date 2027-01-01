//! Linux reports discrete wheel notches as three lines. The desktop reader
//! sizes each notch from the window height. GPUI's line height is rounded
//! to a whole pixel and virtual lists use their own fixed line height.
use gpui::*;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default, Clone)]
pub struct Wheel(Rc<Cell<Option<Burst>>>);

#[derive(Clone, Copy)]
struct Burst {
    at: Instant,
    position: Point<Pixels>,
    remainder: Point<f32>,
}

impl Wheel {
    pub fn pixels(&self, event: &ScrollEvent, window: &Window, cx: &App) -> Point<Pixels> {
        let ScrollDelta::Lines(lines) = event.delta else {
            return event.delta.pixel_delta(px(1.));
        };
        let now = cx.background_executor().now();
        let viewport = window.viewport_size();
        // At 720, 900 and 1080 logical pixels the reference moves
        // 240, 279 and 315 pixels for two notches (six lines).
        let scale = |extent: Pixels| f32::from(extent).cbrt().powi(2).floor() * 0.5;
        let mut delta = point(
            lines.x * scale(viewport.width),
            lines.y * scale(viewport.height),
        );
        // GTK scroll offsets land on integer positions. Preserve fractional
        // pixels between consecutive events from the same wheel gesture.
        if let Some(burst) = self.0.get()
            && burst.position == event.position
            && now.duration_since(burst.at) < Duration::from_millis(100)
        {
            delta += burst.remainder;
        }
        let offset = delta.map(f32::ceil);
        self.0.set(Some(Burst {
            at: now,
            position: event.position,
            remainder: delta - offset,
        }));
        offset.map(px)
    }

    pub fn listener(&self) -> impl IntoElement + use<> {
        let wheel = self.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture
                        || !matches!(event.delta, ScrollDelta::Lines(_))
                    {
                        return;
                    }
                    let mut scaled = event.clone();
                    scaled.delta = ScrollDelta::Pixels(wheel.pixels(event, window, cx));
                    cx.stop_propagation();
                    // Dispatch once the current event has returned its listeners.
                    // GPUI still handles the hit target, nested panes and clipping.
                    window.defer(cx, move |window, cx| {
                        window.dispatch_event(PlatformInput::Scroll(scaled), cx);
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
