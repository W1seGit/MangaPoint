//! The same entry supports a percentage, a fit mode and a horizontal scrub
//! in two independent places. Only the conversion zoom changes the file.
use super::*;
use conversion_rules::{ZoomPick, zoom_pick};
use converter::process::{PageZoom, ZOOM_FIT, ZOOM_MAX};
use illustrations::icon;
use preview::rules::Zoom;
use send_panel::MUTED;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Conversion,
    Preview,
}
use Target::*;
impl Target {
    fn prefix(self) -> &'static str {
        match self {
            Conversion => "conversion",
            Preview => "preview",
        }
    }
    fn limits(self) -> (u16, u16) {
        match self {
            Conversion => (ZOOM_FIT, ZOOM_MAX),
            Preview => (Zoom::MIN_PERCENT, Zoom::MAX_PERCENT),
        }
    }
    fn choices(self) -> &'static [u16] {
        match self {
            Conversion => &[125, 150, 200, 250, 300],
            Preview => &[50, 75, 90, 100, 125, 150, 200],
        }
    }
}
struct Scrub {
    target: Target,
    initial: ZoomPick,
    x: Pixels,
    travel: f32,
    value: f32,
    last: Option<Instant>,
}
impl Scrub {
    fn update(&mut self, x: Pixels, shift: bool, alt: bool) -> Option<ZoomPick> {
        let dx: f32 = (x - self.x).into();
        self.x = x;
        if dx == 0. || dx.abs() > 150. {
            return None;
        }
        self.travel += dx.abs();
        if self.travel < 4. {
            return None;
        }
        let (min, max) = self.target.limits();
        let step = if shift {
            0.25
        } else if alt {
            5.
        } else {
            1.
        };
        self.value = (self.value + step * dx).clamp(min as f32, max as f32);
        Some(ZoomPick::Percent(self.value.round() as u16))
    }
}
#[derive(Default)]
struct Entry {
    field: Option<Entity<InputState>>,
    displayed: Option<ZoomPick>,
    dirty: bool,
}
#[derive(Default)]
pub(super) struct Fields {
    entries: [Entry; 2],
    open: Option<Target>,
    typing: bool,
    drag: Option<Scrub>,
}
impl Point {
    fn zoom_choice(&self, target: Target) -> ZoomPick {
        match target {
            Conversion => zoom_pick(self.edits.conversion.zoom),
            Preview => match self.ui.editor.zoom {
                Zoom::Fit => ZoomPick::Fit,
                Zoom::Width => ZoomPick::Width,
                Zoom::Custom(n) => ZoomPick::Percent(n),
            },
        }
    }
    fn choose_zoom(&mut self, target: Target, pick: ZoomPick) {
        let zoom = &mut self.ui.zoom;
        zoom.open = None;
        let entry = &mut zoom.entries[target as usize];
        entry.displayed = None;
        entry.dirty = false;
        match target {
            Conversion => {
                let value = match pick {
                    ZoomPick::Fit => PageZoom::Fit,
                    ZoomPick::Width => PageZoom::Width,
                    ZoomPick::Percent(n) => PageZoom::Percent(n).clamped(),
                };
                if value != self.edits.conversion.zoom {
                    self.edits.conversion.zoom = value;
                    self.save_conversion()
                }
            }
            Preview => {
                self.ui.editor.zoom = match pick {
                    ZoomPick::Fit => Zoom::Fit,
                    ZoomPick::Width => Zoom::Width,
                    ZoomPick::Percent(n) => Zoom::Custom(n),
                };
            }
        }
    }

    pub fn sync_zooms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for target in [Conversion, Preview] {
            let value = self.zoom_choice(target);
            let zoom = &mut self.ui.zoom;
            if zoom.drag.as_ref().is_some_and(|d| d.target == target) {
                continue;
            }
            let entry = &mut zoom.entries[target as usize];
            let field = entry.field.get_or_insert_with(|| {
                let field = cx.new(|cx| InputState::new(window, cx));
                cx.subscribe(&field, move |s, field, event: &InputEvent, cx| {
                    if s.page != Export {
                        return;
                    }
                    let zoom = &mut s.ui.zoom;
                    let entry = &mut zoom.entries[target as usize];
                    match event {
                        InputEvent::Focus => {
                            zoom.open = Some(target);
                            zoom.typing = true;
                        }
                        InputEvent::Change => {
                            entry.dirty = entry
                                .displayed
                                .is_some_and(|d| field.read(cx).value() != d.label());
                            return;
                        }
                        InputEvent::Blur | InputEvent::PressEnter { .. } => {
                            let enter = matches!(event, InputEvent::PressEnter { .. });
                            if !entry.dirty && !enter {
                                return;
                            }
                            let (min, max) = target.limits();
                            let pick = ZoomPick::parse(&field.read(cx).value(), min, max)
                                .unwrap_or_else(|| s.zoom_choice(target));
                            s.choose_zoom(target, pick);
                        }
                    }
                    cx.notify();
                })
                .detach();
                field
            });
            if entry.displayed != Some(value) {
                entry.displayed = Some(value);
                entry.dirty = false;
                field.update(cx, |f, cx| f.set_value(value.label(), window, cx));
            }
        }
    }

    pub fn close_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(d) = self.ui.zoom.drag.take() {
            self.choose_zoom(d.target, d.initial);
            return true;
        }
        if let Some(t) = self.ui.zoom.open.take() {
            self.choose_zoom(t, self.zoom_choice(t));
            window.blur(cx);
            return true;
        }
        false
    }

    fn finish_scrub(&mut self) {
        if let Some(d) = self.ui.zoom.drag.take() {
            let value = if d.travel < 4. {
                d.initial
            } else {
                ZoomPick::Percent(d.value.round() as u16)
            };
            self.choose_zoom(d.target, value)
        }
    }

    pub(super) fn scrub_overlay(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        self.ui.zoom.drag.as_ref()?;
        Some(
            div()
                .id("zoom-scrub")
                .absolute()
                .inset_0()
                .occlude()
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, window, cx| {
                    if e.pressed_button != Some(MouseButton::Left) {
                        s.finish_scrub();
                        cx.notify();
                        return;
                    }
                    let Some(d) = s.ui.zoom.drag.as_mut() else {
                        return;
                    };
                    let Some(pick) = d.update(e.position.x, e.modifiers.shift, e.modifiers.alt)
                    else {
                        return;
                    };
                    let t = d.target;
                    let commit = d.last.is_none_or(|at| at.elapsed().as_millis() >= 140);
                    if commit {
                        d.last = Some(Instant::now());
                    }
                    if let Some(input) = s.ui.zoom.entries[t as usize].field.as_ref() {
                        input.update(cx, |field, cx| field.set_value(pick.label(), window, cx));
                    }
                    if commit {
                        s.choose_zoom(t, pick);
                    }
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.finish_scrub();
                        cx.notify()
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.finish_scrub();
                        cx.notify()
                    }),
                ),
        )
    }

    pub(super) fn zoom_field(&self, target: Target, cx: &Context<Self>) -> Stateful<Div> {
        let prefix = target.prefix();
        let open = self.ui.zoom.open == Some(target);
        let conversion = target == Conversion;
        let selected = self.zoom_choice(target);
        let field = self.ui.zoom.entries[target as usize].field.as_ref();
        let controls = row()
            .debug_selector(move || format!("{prefix}-zoom-current-{}", selected.label()))
            .h(px(31.))
            .w_full()
            .gap_0()
            .flex_none()
            .child(
                row()
                    .id(("zoom-scrub-handle", target as usize))
                    .debug_selector(move || format!("{prefix}-zoom-scrub"))
                    .flex_none()
                    .h_full()
                    .pl(px(11.))
                    .pr(px(8.))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .tooltip(tip("Drag left or right to change the zoom"))
                    .hover(|e| e.bg(rgb(THIRD)))
                    .child(icon("move-horizontal", MUTED, 15.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, window, cx| {
                            s.ui.zoom.open = None;
                            s.ui.zoom.drag = Some(Scrub {
                                target,
                                initial: selected,
                                x: e.position.x,
                                travel: 0.,
                                value: match selected {
                                    ZoomPick::Percent(n) => n as f32,
                                    _ => 100.,
                                },
                                last: None,
                            });
                            window.prevent_default();
                            cx.notify()
                        }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .debug_selector(move || format!("{prefix}-zoom-field"))
                    .when_some(field, |e, f| {
                        e.child(
                            Input::new(f)
                                .aria_label("Zoom")
                                .appearance(false)
                                .text_color(rgb(INK))
                                .text_size(px(12.76))
                                .h(px(28.))
                                .relative()
                                .top(px(-2.)),
                        )
                    }),
            );
        let controls = ZoomField {
            body: controls,
            field: field.cloned(),
            open,
            toggle: row()
                .id(("zoom-toggle", target as usize))
                .debug_selector(move || format!("{prefix}-zoom-toggle"))
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.ui.zoom.open = (!open).then_some(target);
                    s.ui.zoom.typing = false;
                    cx.notify()
                })),
        };
        let mut root = col()
            .id(("zoom-entry", target as usize))
            .relative()
            .gap_0()
            .flex_none()
            .when(!conversion, |el| el.w(px(172.)))
            .child(controls);
        if open {
            let mut list = menu_surface().mt(px(2.)).gap(px(2.)).w_full().flex_none();
            for (i, pick) in [ZoomPick::Fit, ZoomPick::Width]
                .into_iter()
                .chain(target.choices().iter().copied().map(ZoomPick::Percent))
                .enumerate()
            {
                if i == 2 {
                    list = list.child(
                        div()
                            .h(px(1.))
                            .mx(px(6.))
                            .my(px(if conversion { 2. } else { 5. }))
                            .bg(rgb(THIRD)),
                    );
                }
                let label = pick.label();
                let selector = format!("{prefix}-{label}");
                list = list.child(
                    row()
                        .id(("pick-zoom", i))
                        .role(Role::ListBoxOption)
                        .aria_selected(pick == selected)
                        .tab_index(0)
                        .focus_visible(button::focus_outline)
                        .debug_selector(move || selector.clone())
                        .w_full()
                        .h(px(if conversion { 29. } else { 35. }))
                        .flex_none()
                        .rounded(px(13.))
                        .px(px(12.))
                        .cursor_pointer()
                        .when(pick == selected, |e| e.bg(rgb(THIRD)))
                        .hover(|e| e.bg(rgb(THIRD)))
                        .child(label)
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.choose_zoom(target, pick);
                            window.blur(cx);
                            cx.notify()
                        })),
                );
            }
            let dismiss = cx.listener(move |s, _: &MouseDownEvent, _, cx| {
                if s.ui.zoom.open == Some(target) {
                    s.ui.zoom.open = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            });
            let list = if conversion {
                list.shadow(vec![])
            } else {
                list.w(px(150.))
            };
            let menu = self.zoom_choices(
                menu_in(
                    list.relative(),
                    "zoom-options",
                    0.,
                    self.settings.animations,
                ),
                self.ui.zoom.typing,
                cx,
            );
            root = if conversion {
                root.on_mouse_down_out(dismiss).child(menu)
            } else {
                // The menu floats above the page. Include the field in the
                // dismissal bounds so clicks on either surface stay inside.
                let popup = div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w_full()
                    .pt(px(35.))
                    .on_mouse_down_out(dismiss)
                    .child(menu);
                root.child(deferred(popup).with_priority(1))
            };
        }
        root
    }
}
