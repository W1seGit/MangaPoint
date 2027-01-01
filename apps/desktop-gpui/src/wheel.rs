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
pub struct Wheel(Rc<State>);

#[derive(Default)]
struct State {
    burst: Cell<Option<Burst>>,
    motion: Cell<Option<Motion>>,
    scheduled: Cell<bool>,
}

struct Motion {
    event: ScrollEvent,
    remaining: Point<Pixels>,
    last_frame: Instant,
    end: Instant,
}

const GLIDE: Duration = Duration::from_millis(150);
// Small hand movements while turning the wheel are still one gesture.
const POINTER_SLOP: f64 = 8.;

#[derive(Clone, Copy)]
struct Burst {
    at: Instant,
    position: Point<Pixels>,
    remainder: Point<f32>,
}

impl Wheel {
    fn pixels(&self, event: &ScrollEvent, window: &Window, cx: &App) -> Point<Pixels> {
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
        if let Some(burst) = self.0.burst.get()
            && (burst.position - event.position).magnitude() <= POINTER_SLOP
            && now.duration_since(burst.at) < Duration::from_millis(100)
        {
            delta += burst.remainder;
        }
        let offset = delta.map(f32::ceil);
        self.0.burst.set(Some(Burst {
            at: now,
            position: event.position,
            remainder: delta - offset,
        }));
        offset.map(px)
    }

    pub fn cancel(&self) {
        self.0.motion.set(None);
        self.0.burst.set(None);
    }

    fn glide(&self, event: &ScrollEvent, delta: Point<Pixels>, window: &Window, cx: &App) {
        let now = cx.background_executor().now();
        let mut motion = Motion {
            event: event.clone(),
            remaining: delta,
            last_frame: now,
            end: now + GLIDE,
        };
        if let Some(previous) = self.0.motion.take()
            && (previous.event.position - event.position).magnitude() <= POINTER_SLOP
            && previous.event.modifiers == event.modifiers
            && previous.remaining.x * f32::from(delta.x) >= px(0.)
            && previous.remaining.y * f32::from(delta.y) >= px(0.)
        {
            // Add only the unconsumed distance. Keep the frame clock running
            // even if several notches arrive between two refreshes.
            motion.remaining += previous.remaining;
            motion.last_frame = previous.last_frame;
        }
        self.0.motion.set(Some(motion));
        self.schedule(window);
    }

    fn schedule(&self, window: &Window) {
        if !self.0.scheduled.replace(true) {
            let wheel = self.clone();
            window.on_next_frame(move |window, cx| wheel.tick(window, cx));
        }
    }

    fn tick(&self, window: &mut Window, cx: &mut App) {
        self.0.scheduled.set(false);
        let Some(mut motion) = self.0.motion.take() else {
            return;
        };
        // Dispatching a GPUI scroll also sets the pointer position. Never
        // restore stale input or send the tail of a gesture into a new pane.
        let position = window.mouse_position();
        if (position - motion.event.position).magnitude() > POINTER_SLOP
            || window.modifiers() != motion.event.modifiers
        {
            return;
        }
        let now = cx.background_executor().now();
        // Cubic ease-out, sampled in elapsed time rather than frame counts.
        let left = motion.end.saturating_duration_since(now).as_secs_f32();
        let duration = (motion.end - motion.last_frame).as_secs_f32();
        let step = (motion.remaining * (1. - (left / duration).powi(3))).map(|v| v.round());
        if step != Point::default() {
            motion.remaining -= step;
            let event = ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(step),
                ..motion.event.clone()
            };
            window.dispatch_event(PlatformInput::Scroll(event), cx);
        }
        if motion.remaining != Point::default() {
            motion.last_frame = now;
            self.0.motion.set(Some(motion));
            self.schedule(window);
        }
    }

    pub fn listener(&self, smooth: bool) -> impl IntoElement + use<> {
        let wheel = self.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let clicks = wheel.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture {
                        clicks.cancel();
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    if matches!(event.delta, ScrollDelta::Pixels(_)) {
                        // Native trackpad/touch input takes over immediately.
                        // During our own dispatch tick() holds the motion.
                        wheel.0.motion.set(None);
                        return;
                    }
                    cx.stop_propagation();
                    let delta = wheel.pixels(event, window, cx);
                    if smooth && !event.modifiers.control {
                        wheel.glide(event, delta, window, cx);
                        return;
                    }
                    wheel.0.motion.set(None);
                    let mut scaled = event.clone();
                    scaled.delta = ScrollDelta::Pixels(delta);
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
