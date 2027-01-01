//! Keep manual crops (a source piece, chapter, or series) independent of
//! the converter's four whole-percent cuts made before automatic trimming.
use super::*;
use conversion_rules::help;
use illustrations::icon;
use library::{CropRect, CropScope};
use send_panel::{LINE, MUTED};

const IDS: [&str; 8] = [
    "crop-left",
    "crop-top",
    "crop-right",
    "crop-bottom",
    "margin-top",
    "margin-bottom",
    "margin-left",
    "margin-right",
];
const NAMES: [&str; 8] = [
    "Left %", "Top %", "Right %", "Bottom %", "Top", "Bottom", "Left", "Right",
];

#[derive(Default)]
pub(super) struct Inputs {
    fields: Vec<Entity<InputState>>,
    shown: [Option<f32>; 8],
    editing: Option<usize>,
    pub(super) pending: Option<Task<()>>,
    pub(super) margins_dirty: bool,
}

impl Point {
    fn crop_values(&self) -> [f32; 8] {
        let [left, top, right, bottom] = self.crop.as_array();
        let m = &self.edits.conversion.margins;
        [
            left * 100.,
            top * 100.,
            right * 100.,
            bottom * 100.,
            m.top as f32,
            m.bottom as f32,
            m.left as f32,
            m.right as f32,
        ]
    }

    fn edit_edge(&mut self, index: usize, value: f32, cx: &mut Context<Self>) {
        if index < 4 {
            if self.ui.crop_key.is_none() {
                return;
            }
            let mut cuts = self.crop.as_array();
            cuts[index] = value / 100.;
            let [left, top, right, bottom] = cuts;
            let next = CropRect {
                left,
                top,
                right,
                bottom,
            }
            .normalized();
            if next == self.crop {
                return;
            }
            self.crop = next;
        } else {
            let m = &mut self.edits.conversion.margins;
            let target = match index {
                4 => &mut m.top,
                5 => &mut m.bottom,
                6 => &mut m.left,
                _ => &mut m.right,
            };
            let next = value.clamp(0., 40.).round() as u8;
            if next == *target {
                return;
            }
            *target = next;
            self.ui.inspector.margins_dirty = true;
        }
        // Coalesce keystrokes. Values update immediately while decoding and
        // conversion stay out of the event handler.
        self.ui.inspector.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.page != Export {
                    return;
                }
                if std::mem::take(&mut s.ui.inspector.margins_dirty) {
                    s.save_edits();
                } else if s.drag.is_none() {
                    s.refresh_crop();
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn nudge_edge(&mut self, i: usize, delta: f32, cx: &mut Context<Self>) {
        let step = if i < 4 { 0.1 } else { 1. };
        self.ui.inspector.editing = None;
        self.edit_edge(i, self.crop_values()[i] + step * delta, cx);
    }
    pub(super) fn sync_crop_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let values = self.crop_values();
        let form = &mut self.ui.inspector;
        for (i, value) in values.into_iter().enumerate() {
            if i >= form.fields.len() {
                let field = cx.new(|cx| InputState::new(window, cx));
                cx.subscribe_in(
                    &field,
                    window,
                    move |s, field, event: &InputEvent, window, cx| {
                        if s.page != Export {
                            return;
                        }
                        let form = &mut s.ui.inspector;
                        match event {
                            InputEvent::Focus => form.editing = Some(i),
                            InputEvent::Change => {
                                if field.read(cx).focus_handle(cx).is_focused(window)
                                    && let Ok(n) = field.read(cx).value().trim().parse::<f32>()
                                    && n.is_finite()
                                {
                                    form.editing = Some(i);
                                    s.edit_edge(i, n, cx);
                                }
                                return;
                            }
                            InputEvent::Blur | InputEvent::PressEnter { .. } => {
                                if form.editing == Some(i) {
                                    form.editing = None;
                                }
                                form.shown[i] = None;
                                if matches!(event, InputEvent::PressEnter { .. }) {
                                    window.focus(&s.page_focus, cx);
                                }
                            }
                        }
                        cx.notify();
                    },
                )
                .detach();
                form.fields.push(field);
            }
            if form.editing != Some(i) && form.shown[i] != Some(value) {
                form.shown[i] = Some(value);
                let text = if i < 4 {
                    format!("{value:.2}")
                } else {
                    value.to_string()
                };
                form.fields[i].update(cx, |field, cx| field.set_value(text, window, cx));
            }
        }
    }

    fn edge_number(&self, i: usize, cx: &Context<Self>) -> Div {
        let name = IDS[i];
        let manual = i < 4;
        let active = self.ui.inspector.editing == Some(i);
        let field = &self.ui.inspector.fields[i];
        let arrows = stepper(cx, name, move |s, d, cx| s.nudge_edge(i, d, cx));
        let number = row()
            .id(name)
            .gap_0()
            .bg(rgb(SUB))
            .h(px(32.))
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(if active { INK } else { SUB }))
            .pr(px(if manual { 10. } else { 13. }))
            .overflow_hidden()
            .child(
                div()
                    .debug_selector(move || name.into())
                    .flex_1()
                    .min_w_0()
                    .h(px(30.))
                    .child(
                        Input::new(field)
                            .aria_label(NAMES[i])
                            .appearance(false)
                            .text_color(rgb(INK))
                            .text_size(px(12.5))
                            .h(px(30.))
                            .relative()
                            .top(px(-1.)),
                    ),
            )
            .child(arrows)
            .capture_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                let delta = match e.keystroke.key.as_str() {
                    "up" => 1.,
                    "down" => -1.,
                    _ => return,
                };
                s.nudge_edge(i, delta, cx);
                cx.stop_propagation()
            }));
        col()
            .gap(px(if manual { 4. } else { 3. }))
            .flex_1()
            .min_w_0()
            .text_color(rgb(MUTED))
            .text_size(px(11.6))
            .line_height(px(14.))
            .child(NAMES[i])
            .child(number)
    }

    fn numbers(&self, base: usize, cx: &Context<Self>) -> Div {
        col().gap(px(8.)).children([base, base + 2].map(|i| {
            row()
                .gap(px(8.))
                .child(self.edge_number(i, cx))
                .child(self.edge_number(i + 1, cx))
        }))
    }

    pub(super) fn edge_cuts(&self, cx: &Context<Self>) -> Div {
        col()
            .mt(px(12.))
            .gap(px(6.))
            .pb(px(10.))
            .text_color(rgb(MUTED))
            .child(
                row()
                    .gap(px(6.))
                    .line_height(px(17.))
                    .child("Cut from the edges (%)")
                    .child(field_help("all-margins", help::MARGINS)),
            )
            .child(self.numbers(4, cx))
            .when(!self.edits.conversion.margins.is_none(), |el| {
                el.child(
                    button(cx, "Clear", false, |s, _| {
                        s.edits.conversion.margins = Default::default();
                        s.save_edits()
                    })
                    .debug_selector(|| "margin-clear".into())
                    .bg(rgb(DARK))
                    .text_color(rgb(MUTED)),
                )
            })
    }

    pub(super) fn manual_crop(&self, cx: &Context<Self>) -> Div {
        let mut section = col()
            .gap_0()
            .border_y_1()
            .border_color(rgb(THIRD))
            .py(px(14.));
        let Some((chapter, key)) = &self.ui.crop_key else {
            return section;
        };
        let saved = self.edits.crops.scope_for(chapter, key);
        let label = match saved {
            Some(CropScope::Page) => "Saved on this page",
            Some(CropScope::Chapter) => "Inherited from this chapter",
            Some(CropScope::Series) => "Inherited from this series",
            None => "No manual crop saved",
        };
        let modified = self.crop != self.edits.crops.effective(chapter, key).unwrap_or_default();
        let editing = self.ui.controls.manual;
        let caption = || {
            div()
                .line_height(px(17.4))
                .text_size(px(11.6))
                .text_color(rgb(MUTED))
                .my(px(5.))
        };
        section = section
            .child(
                row()
                    .gap(px(8.))
                    .justify_between()
                    .child(
                        row()
                            .gap(px(6.))
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(13.775))
                            .child(icon("crop", INK, 15.).flex_none())
                            .child("Manual crop"),
                    )
                    .child(
                        button(
                            cx,
                            if editing { "Editing" } else { "Edit crop" },
                            false,
                            |s, _| {
                                s.ui.controls.manual ^= true;
                                s.ui.compare = true;
                                if s.ui.controls.manual {
                                    s.ui.tab = 0;
                                }
                            },
                        )
                        .debug_selector(|| "crop-edit".into())
                        .text_size(px(13.05))
                        .font_weight(FontWeight::MEDIUM),
                    ),
            )
            .child(caption().child(if modified {
                format!("{label} · unsaved changes")
            } else {
                label.to_owned()
            }));
        if !(editing || saved.is_some() || modified) {
            return section;
        }
        let mut scope = row()
            .id("manual-crop-scope")
            .role(Role::Group)
            .aria_label("Manual crop scope")
            .h(px(33.))
            .gap_0()
            .border_1()
            .border_color(rgb(LINE))
            .rounded(px(8.))
            .overflow_hidden();
        for (id, title, value) in [
            ("crop-page", "This page", CropScope::Page),
            ("crop-chapter", "Chapter", CropScope::Chapter),
            ("crop-series", "Series", CropScope::Series),
        ] {
            let active = self.ui.crop_scope == value;
            scope = scope.child(
                row()
                    .id(id)
                    .button_role(title)
                    .aria_toggled(active.into())
                    .debug_selector(move || id.into())
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.325))
                    .text_color(rgb(MUTED))
                    .when(active, |e| {
                        e.bg(rgb(INK))
                            .text_color(rgb(DARK))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |e| e.hover(|e| e.bg(rgb(THIRD))))
                    .child(title)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.ui.crop_scope = value;
                        cx.notify()
                    })),
            );
        }
        let actions = row()
            .flex_wrap()
            .gap_2()
            .gap(px(6.))
            .mt(px(5.))
            .child(
                button(cx, "Apply crop", true, |s, _| {
                    s.apply_crop(Some(s.crop));
                    s.success("Crop saved. The export uses these same settings.");
                })
                .debug_selector(|| "apply-crop".into())
                .text_size(px(13.05))
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                button(cx, "Reset scope", false, |s, _| s.apply_crop(None))
                    .debug_selector(|| "reset-crop".into())
                    .text_size(px(13.05))
                    .text_color(rgb(MUTED))
                    .bg(rgb(DARK)),
            )
            .when(modified, |el| {
                el.child(
                    button(cx, "Cancel", false, |s, _| s.discard_draft())
                        .debug_selector(|| "discard-crop".into())
                        .text_size(px(13.05))
                        .text_color(rgb(MUTED))
                        .bg(rgb(DARK)),
                )
            });
        section
            .child(self.numbers(0, cx).mt(px(5.)).mb(px(10.)))
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .text_size(px(11.6))
                    .mb(px(5.))
                    .child("Apply to"),
            )
            .child(scope)
            .child(caption().child(match self.ui.crop_scope {
                CropScope::Page => "Only this source section changes.",
                CropScope::Chapter => {
                    "All reader pages in this chapter. Page overrides stay in place."
                }
                CropScope::Series => {
                    "All chapters in this series. Narrower overrides stay in place."
                }
            }))
            .child(actions)
    }
    fn discard_draft(&mut self) {
        if let Some((chapter, key)) = &self.ui.crop_key {
            self.crop = self.edits.crops.effective(chapter, key).unwrap_or_default();
            self.refresh_crop();
        }
    }
}

/// Compact native step buttons used by the numeric fields in the editor.
pub(crate) fn stepper(
    cx: &Context<Point>,
    id: &'static str,
    change: impl Fn(&mut Point, f32, &mut Context<Point>) + Copy + 'static,
) -> Div {
    col()
        .gap_0()
        .flex_none()
        .w(px(16.))
        .h(px(17.))
        .rounded(px(2.))
        .border_1()
        .border_color(rgb(0x555555))
        .bg(rgb(0x343434))
        .children(
            [("▴", 1.), ("▾", -1.)]
                .into_iter()
                .enumerate()
                .map(|(i, (label, delta))| {
                    row()
                        .id((id, i))
                        .role(Role::Button)
                        .aria_label(if i == 0 { "Increase" } else { "Decrease" })
                        .debug_selector(move || {
                            format!("{id}-{}", if i == 0 { "next" } else { "previous" })
                        })
                        .flex_1()
                        .min_h_0()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(rgb(0xd6d6d6))
                        .text_size(px(8.))
                        .line_height(px(7.5))
                        .hover(|e| e.bg(rgb(0x575757)))
                        .child(label)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            change(s, delta, cx);
                            cx.notify()
                        }))
                }),
        )
}
